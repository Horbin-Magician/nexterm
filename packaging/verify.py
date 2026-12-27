"""Verify a matched Windows/macOS build before a GitHub Release is created."""
import json
import os
from pathlib import Path, PurePosixPath
import plistlib
import stat
import zipfile

from build import COMMIT, DIST, ROOT, VERSION, metadata, sha


def verify_archive(path, info):
    """Independently verify the downloadable ZIP and its embedded build identity."""
    mac = info["platform"] == "macos-arm64"
    prefix = "Nexterm.app/Contents/" if mac else "Nexterm/"
    binary = prefix + ("MacOS/nexterm" if mac else "nexterm.exe")
    resources = prefix + ("Resources/" if mac else "")
    inventory = {binary} | {resources + name for name in (
        "LICENSE", "README.txt", "version.json", "THIRD-PARTY-NOTICES.txt")}
    if mac:
        inventory |= {prefix + "_CodeSignature/CodeResources", prefix + "Info.plist",
                      resources + "Nexterm.icns"}
    with zipfile.ZipFile(path) as archive:
        seen = set()
        for item in archive.infolist():
            name = item.filename
            if (name in seen or "\\" in name or ".." in PurePosixPath(name).parts or
                    not name.startswith(prefix.split("/")[0] + "/") or
                    stat.S_ISLNK(item.external_attr >> 16)):
                raise ValueError(f"invalid ZIP entry {name!r}")
            seen.add(name)
        files = {name for name in seen if not name.endswith("/")}
        if files != inventory or archive.testzip() is not None:
            raise ValueError(f"unexpected or damaged ZIP contents in {path.name}")
        if archive.getinfo(binary).file_size == 0:
            raise ValueError("empty executable")
        if mac:
            if not (archive.getinfo(binary).external_attr >> 16) & 0o111:
                raise ValueError("macOS executable bit lost")
            plist = plistlib.loads(archive.read(prefix + "Info.plist"))
            if (plist["CFBundleVersion"] != VERSION or plist["CFBundleShortVersionString"] != VERSION or
                    plist["CFBundleExecutable"] != "nexterm" or
                    plist["CFBundleURLTypes"][0]["CFBundleURLSchemes"] != ["ssh"]):
                raise ValueError("unexpected macOS bundle metadata")
        if json.loads(archive.read(resources + "version.json")) != {
                k: v for k, v in info.items() if k != "files"}:
            raise ValueError("embedded and published version information differs")
        for name, source in [("LICENSE", ROOT / "LICENSE"), ("README.txt", ROOT / "packaging/README.txt")]:
            if archive.read(resources + name).decode("utf-8").splitlines() != source.read_text(
                    encoding="utf-8").splitlines():
                raise ValueError(f"stale {name} in {path.name}")
        notices = archive.read(resources + "THIRD-PARTY-NOTICES.txt")
        if not notices.startswith(f"Nexterm | Third-party notices | {info['platform']}\n".encode()):
            raise ValueError("wrong ZIP license notices")


def verify(directory):
    expected = {}
    for label, ext, signature in [("windows-x64", "msi", "unsigned"), ("macos-arm64", "dmg", "ad-hoc")]:
        base = f"Nexterm-{VERSION}-{label}"
        path = directory / (base + ".json")
        if path.is_symlink():
            raise ValueError("manifest must not be a link")
        info = json.loads(path.read_bytes())
        if info["notarized"] is not False or not info["built_on"]:
            raise ValueError(f"unexpected platform declaration in {path.name}")
        if (info["name"], info["version"], info["commit"], info["platform"], info["signature"],
            info["lockfile_sha256"]) != ("Nexterm", VERSION, COMMIT, label, signature, metadata()["lockfile_sha256"]):
            raise ValueError(f"mismatched metadata in {path}")
        expected[path.name] = sha(path)
        if set(info["files"]) != {base + ".zip", f"{base}.{ext}"}:
            raise ValueError(f"incomplete artifact list in {path}")
        for name, details in info["files"].items():
            artifact = directory / name
            if (artifact.is_symlink() or sha(artifact) != details["sha256"] or
                    artifact.stat().st_size != details["size"] or details["size"] == 0):
                raise ValueError(f"checksum/size mismatch: {name}")
            if name.endswith(".zip"):
                verify_archive(artifact, info)
            expected[name] = details["sha256"]
    if set(p.name for p in directory.iterdir()) - {"SHA256SUMS"} != set(expected):
        raise ValueError("unexpected files in release directory")
    checksums = "".join(f"{digest}  {name}\n" for name, digest in sorted(expected.items()))
    output = directory / "SHA256SUMS"
    if output.is_symlink() or (output.exists() and output.read_bytes() != checksums.encode()):
        raise ValueError("mismatched SHA256SUMS")
    output.write_text(checksums, encoding="utf-8", newline="\n")
    print(checksums)


if __name__ == "__main__":
    if os.getenv("GITHUB_REF_TYPE") == "tag" and os.getenv("GITHUB_REF_NAME") != f"v{VERSION}":
        raise ValueError("unexpected release tag")
    verify(Path(os.getenv("NEXTERM_DIST", DIST)))
