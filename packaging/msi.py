"""WiX packaging and an isolated major-upgrade transaction test."""
import os
from pathlib import Path
import shutil
import subprocess

import window_check

HERE = Path(__file__).resolve().parent
FIXTURE_VERSION = "0.0.1"


def compile_package(source, version, obj, installer, definition=None):
    wix = Path(os.getenv("WIX_BIN", Path(os.environ.get("WIX", r"C:\Program Files (x86)\WiX Toolset v3.14")) / "bin"))
    subprocess.run([wix / "candle.exe", "-nologo", "-arch", "x64", f"-dSource={source}", f"-dVersion={version}",
                    f"-dIcon={HERE / 'Nexterm.ico'}", "-out", obj, definition or HERE / "Nexterm.wxs"],
                   check=True, timeout=180)
    subprocess.run([wix / "light.exe", "-nologo", "-spdb", "-out", installer, obj], check=True, timeout=180)


def fixtures(tmp, source, version):
    """Both test packages live in a disposable directory, never in dist.

    There is no earlier public binary. Use the same EXE and distinguish the
    baseline via a lower MSI ProductVersion and a unique installed resource.
    """
    older = tmp / "baseline"
    shutil.copytree(source, older)
    (older / "README.txt").write_text("Synthetic packaging test, never distribute.\n", encoding="utf-8")
    baseline = tmp / "baseline.msi"
    compile_package(older, FIXTURE_VERSION, tmp / "baseline.wixobj", baseline)

    # InstallExecute applies the queued changes inside the transaction.
    # A type 19 error then aborts before InstallFinalize can commit them.
    doc = (HERE / "Nexterm.wxs").read_text(encoding="utf-8")
    if doc.count("</Product>") != 1:
        raise ValueError("unrecognized WiX product")
    definition = tmp / "interrupt.wxs"
    definition.write_text(doc.replace("</Product>", """
    <CustomAction Id="StopTestUpgrade" Error="Nexterm test rollback checkpoint"/>
    <InstallExecuteSequence>
      <InstallExecute Sequence="6500"/>
      <Custom Action="StopTestUpgrade" After="InstallExecute">WIX_UPGRADE_DETECTED</Custom>
    </InstallExecuteSequence>
  </Product>"""), encoding="utf-8")
    failed = tmp / "interrupt.msi"
    compile_package(source, version, tmp / "interrupt.wixobj", failed, definition)
    return older, baseline, failed


def test_upgrade(tmp, source, version, installer, destination, verify):
    if not window_check.hosted() or destination.exists():
        raise RuntimeError("upgrade test requires an empty hosted runner")
    import winreg

    older, baseline, failed = fixtures(tmp, source, version)

    def current(expected, resources):
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Horbin\Nexterm") as key:
            actual = winreg.QueryValueEx(key, "Version")[0]
        if actual != expected:
            raise ValueError(f"expected installed version {expected}, got {actual}")
        verify(resources, destination.parent)
        if destination.read_bytes() != (resources / "nexterm.exe").read_bytes():
            raise ValueError("installed binary changed during upgrade")
        window_check.preserved()

    def change(action, path, *args, check=True):
        return subprocess.run(["msiexec.exe", action, path, "/qn", "/norestart", *args],
                              check=check, timeout=180).returncode

    def expect_blocked(package, log, message):
        result = change("/i", package, "/l*v", log, check=False)
        data = log.read_bytes()
        text = data.decode("utf-16" if data.startswith(b"\xff\xfe") else "mbcs", errors="replace")
        if result != 1603 or message not in text:
            raise RuntimeError(f"MSI did not stop at the expected checkpoint ({result}, {log.name})")

    change("/i", baseline)
    installed = baseline
    try:
        current(FIXTURE_VERSION, older)
        expect_blocked(failed, tmp / "interrupted.log", "Nexterm test rollback checkpoint")
        current(FIXTURE_VERSION, older)
        window_check.exercise(destination)
        print("PASS: interrupted MSI restored baseline product, files, window and profile", flush=True)
        change("/i", installer)
        installed = installer
        current(version, source)
        window_check.exercise(destination)
        print("PASS: published MSI upgrades the synthetic baseline and opens the existing profile", flush=True)
        expect_blocked(baseline, tmp / "downgrade.log", "A newer version is already installed.")
        current(version, source)
        window_check.exercise(destination)
        print("PASS: downgrade blocked, current files, window and profile retained", flush=True)
    finally:
        change("/x", installed)
    if destination.exists():
        raise ValueError("upgraded application was not removed")
    window_check.preserved()
