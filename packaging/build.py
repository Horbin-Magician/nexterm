"""Build native installers and portable packages from the same release binary."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
import zipfile

import msi
import window_check

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
COMMIT = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
DIST = ROOT / "dist"
WIN = sys.platform == "win32"
LABEL = "windows-x64" if WIN else "macos-arm64"
BASE = f"Nexterm-{VERSION}-{LABEL}"


def sha(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def run(*args, **kwargs):
    return subprocess.run(args, check=True, timeout=180, **kwargs)


def disk_image(*args):
    """macOS may retain a short-lived exclusive lock just after image creation."""
    for attempt in range(5):
        try:
            result = run("hdiutil", *args, stderr=subprocess.PIPE, text=True)
        except subprocess.CalledProcessError as exc:
            print(exc.stderr, file=sys.stderr, flush=True)
            busy = ("Resource temporarily unavailable", "Resource busy")
            if attempt == 4 or not any(s in (exc.stderr or "") for s in busy):
                raise
            time.sleep(2 ** attempt)
        else:
            if result.stderr:
                print(result.stderr, file=sys.stderr)
            return


def version(binary):
    result = run(binary, "--version", capture_output=True, text=True)
    if result.stdout.strip() != f"Nexterm {VERSION}":
        raise ValueError(f"unexpected binary version: {result.stdout!r}")


def metadata():
    return {"name": "Nexterm", "version": VERSION, "platform": LABEL, "commit": COMMIT,
            "built_on": platform.platform(), "signature": "unsigned" if WIN else "ad-hoc",
            "notarized": False, "lockfile_sha256": sha(ROOT / "Cargo.lock")}


def common(destination):
    shutil.copyfile(ROOT / "LICENSE", destination / "LICENSE")
    shutil.copyfile(HERE / "README.txt", destination / "README.txt")
    notices = ROOT / "target/notices" / f"{LABEL}.txt"
    if not notices.read_text(encoding="utf-8").startswith(f"Nexterm | Third-party notices | {LABEL}"):
        raise ValueError("wrong third-party notices")
    shutil.copyfile(notices, destination / "THIRD-PARTY-NOTICES.txt")
    (destination / "version.json").write_text(json.dumps(metadata(), indent=2) + "\n", encoding="utf-8")


def verify_resources(origin, packaged):
    for name in ["LICENSE", "THIRD-PARTY-NOTICES.txt", "README.txt", "version.json"]:
        file = packaged / name
        if file.is_symlink() or sha(file) != sha(origin / name):
            raise ValueError(f"packaged file changed: {name}")


def windows(tmp, binary):
    source = tmp / "Nexterm"
    source.mkdir()
    shutil.copy2(binary, source / "nexterm.exe")
    common(source)
    archive = DIST / f"{BASE}.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as output:
        for path in sorted(source.iterdir()):
            output.write(path, path.relative_to(tmp))
    with zipfile.ZipFile(archive) as output:
        output.extractall(tmp / "test")
    extracted = tmp / "test/Nexterm/nexterm.exe"
    version(extracted)
    if sha(extracted) != sha(binary):
        raise ValueError("packaged executable changed")
    verify_resources(source, extracted.parent)
    window_check.exercise(extracted)
    installer = DIST / f"{BASE}.msi"
    msi.compile_package(source, VERSION, tmp / "Nexterm.wixobj", installer)
    # Only exercise a real install on a disposable hosted CI machine.
    if window_check.hosted():
        destination = Path(os.environ["LOCALAPPDATA"]) / "Nexterm/nexterm.exe"
        if destination.exists():
            raise RuntimeError("unexpected pre-existing installation")
        run("msiexec.exe", "/i", installer, "/qn", "/norestart")
        try:
            version(destination)
            import winreg
            command = r"Software\Classes\Nexterm.SSH\shell\open\command"
            registration = r"Software\Horbin\Nexterm\Capabilities\URLAssociations"
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, command) as key:
                value = winreg.QueryValueEx(key, "")[0]
                if value.casefold() != f'"{destination}" --uri "%1"'.casefold():
                    raise ValueError("unexpected SSH handler command")
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, registration) as key:
                if winreg.QueryValueEx(key, "ssh")[0] != "Nexterm.SSH":
                    raise ValueError("missing optional SSH handler")
            if sha(destination) != sha(binary):
                raise ValueError("MSI executable mismatch")
            verify_resources(source, destination.parent)
            window_check.exercise(destination)
        finally:
            run("msiexec.exe", "/x", installer, "/qn", "/norestart")
        if destination.exists():
            raise RuntimeError("MSI did not uninstall")
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, command) as key:
                winreg.QueryValueEx(key, "")
        except FileNotFoundError:
            pass
        else:
            raise RuntimeError("MSI left an SSH handler behind")
        window_check.preserved()
        msi.test_upgrade(tmp, source, VERSION, installer, destination, verify_resources)
    return [archive, installer]


def mac(tmp, binary, *, package_only=False):
    if subprocess.check_output(["lipo", "-archs", binary], text=True).strip() != "arm64":
        raise ValueError("expected arm64 binary")
    staging = tmp / "dmg-source"
    app = staging / "Nexterm.app"
    contents = app / "Contents"
    resources = contents / "Resources"
    resources.mkdir(parents=True)
    common(resources)
    (contents / "MacOS").mkdir()
    executable = "Contents/MacOS/nexterm"
    shutil.copy2(binary, app / executable)
    info = {"CFBundleName": "Nexterm", "CFBundleDisplayName": "Nexterm",
            "CFBundleExecutable": "nexterm", "CFBundleIdentifier": "io.github.horbin-magician.nexterm",
            "CFBundlePackageType": "APPL", "CFBundleInfoDictionaryVersion": "6.0",
            "CFBundleShortVersionString": VERSION, "CFBundleVersion": VERSION,
            "CFBundleURLTypes": [{"CFBundleTypeRole": "Viewer", "CFBundleURLSchemes": ["ssh"],
                                  "CFBundleURLName": "io.github.horbin-magician.nexterm.ssh"}],
            "CFBundleIconFile": "Nexterm.icns", "NSHighResolutionCapable": True,
            "NSHumanReadableCopyright": "Copyright © 2026 Horbin and Nexterm contributors"}
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    icons = tmp / "Nexterm.iconset"
    icons.mkdir()
    for side in (16, 32, 128, 256, 512):
        for scale in (1, 2):
            name = f"icon_{side}x{side}" + ("" if scale == 1 else "@2x") + ".png"
            run("sips", "-z", str(side*scale), str(side*scale), HERE / "Nexterm.png", "--out", icons / name,
                stdout=subprocess.DEVNULL)
    run("iconutil", "-c", "icns", icons, "-o", resources / "Nexterm.icns")
    run("plutil", "-lint", contents / "Info.plist")
    run("codesign", "--force", "--sign", "-", "--timestamp=none", app)
    run("codesign", "--verify", "--strict", "--verbose=2", app)
    archive = DIST / f"{BASE}.zip"
    run("ditto", "-c", "-k", "--keepParent", app, archive)
    if not package_only:
        run("ditto", "-x", "-k", archive, tmp / "test")
        extracted = tmp / "test/Nexterm.app"
        run("codesign", "--verify", "--strict", extracted)
        version(extracted / executable)
        if sha(extracted / executable) != sha(app / executable):
            raise ValueError("ZIP executable differs from the signed app")
        verify_resources(resources, extracted / "Contents/Resources")
        window_check.exercise(extracted / executable)
    (staging / "Applications").symlink_to("/Applications")
    dmg = DIST / f"{BASE}.dmg"
    run("hdiutil", "create", "-ov", "-volname", "Nexterm", "-srcfolder", staging, "-format", "UDZO", dmg)
    if package_only:
        return [archive, dmg]
    disk_image("verify", dmg)
    # A new, empty mount point. Never hide the reference app under
    # the mounted image or compare a file to itself.
    volume = tmp / "dmg-readonly"
    volume.mkdir()
    disk_image("attach", dmg, "-readonly", "-nobrowse", "-mountpoint", volume)
    try:
        delivered = volume / "Nexterm.app"
        run("codesign", "--verify", "--strict", delivered)
        version(delivered / executable)
        if sha(delivered / executable) != sha(app / executable):
            raise ValueError("DMG executable differs from the signed app")
        verify_resources(resources, delivered / "Contents/Resources")
        if (volume / "Applications").readlink() != Path("/Applications"):
            raise ValueError("missing Applications link")
        if window_check.hosted():
            with tempfile.TemporaryDirectory(prefix="nexterm-copy-") as folder:
                installed = Path(folder) / "Applications/Nexterm.app"
                installed.parent.mkdir()
                run("ditto", delivered, installed)
                run("codesign", "--verify", "--strict", installed)
                window_check.exercise(installed / executable)
            window_check.preserved()
    finally:
        disk_image("detach", volume)
    return [archive, dmg]


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--macos-package-only", action="store_true",
                        help="create the macOS artifacts without running the client or mounting the DMG")
    args = parser.parse_args()
    if WIN and args.macos_package_only:
        parser.error("--macos-package-only is only supported on macOS")
    if (WIN and platform.machine().lower() not in ("amd64", "x86_64")) or (
            not WIN and (sys.platform != "darwin" or platform.machine() != "arm64")):
        raise RuntimeError("Build on native Windows x64 or macOS arm64")
    if os.getenv("GITHUB_REF_TYPE") == "tag" and os.getenv("GITHUB_REF_NAME") != f"v{VERSION}":
        raise RuntimeError("release tag must match workspace version")
    if os.getenv("GITHUB_SHA", COMMIT) != COMMIT:
        raise RuntimeError("checkout differs from workflow revision")
    binary = Path(os.getenv("CARGO_TARGET_DIR", ROOT / "target")).resolve() / "release"
    binary /= "nexterm.exe" if WIN else "nexterm"
    if args.macos_package_only:
        # Do not execute even --version in package-only mode. Only accept
        # the ordinary release artifact from the uninstrumented build job.
        if b" (ui-smoke)" in binary.read_bytes():
            raise ValueError("instrumented executables must not be packaged")
    else:
        version(binary)
        window_check.initialize()
    DIST.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="nexterm-package-") as directory:
        tmp = Path(directory)
        artifacts = windows(tmp, binary) if WIN else mac(tmp, binary, package_only=args.macos_package_only)
    report = metadata()
    report["files"] = {p.name: {"sha256": sha(p), "size": p.stat().st_size} for p in artifacts}
    content = json.dumps(report, indent=2) + "\n"
    (DIST / f"{BASE}.json").write_text(content, encoding="utf-8", newline="\n")
    print(content)


if __name__ == "__main__":
    main()
