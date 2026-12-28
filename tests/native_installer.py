"""Exercise the installed Windows client on an empty, disposable hosted account."""
import asyncio
from contextlib import contextmanager
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import tempfile

from native_window import PROJECT, VERSION, WIN, executable, exercise, fixture, window_check


def shortcut():
    # Resolve this account's Programs known folder. Inspect the installed
    # shortcut without saving it, following it or changing shell defaults.
    script = r"""
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$programs = [Environment]::GetFolderPath([Environment+SpecialFolder]::Programs)
$link = Join-Path $programs 'Nexterm.lnk'
if (Test-Path -LiteralPath $link -PathType Leaf) {
    $item = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
    ConvertTo-Json -Compress -InputObject @($item.TargetPath, $item.Arguments, $item.WorkingDirectory)
} else {
    Write-Output 'null'
}
"""
    return json.loads(subprocess.check_output(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script], timeout=30,
    ))


def registration():
    import winreg

    def read(key, name=""):
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, "Software\\" + key) as handle:
                return winreg.QueryValueEx(handle, name)[0]
        except FileNotFoundError:
            return None

    return {
        "version": read(r"Horbin\Nexterm", "Version"),
        "application": read("RegisteredApplications", "Nexterm"),
        "ssh": read(r"Horbin\Nexterm\Capabilities\URLAssociations", "ssh"),
        "protocol": read(r"Classes\Nexterm.SSH", "URL Protocol"),
        "command": read(r"Classes\Nexterm.SSH\shell\open\command"),
        "default": read(r"Microsoft\Windows\Shell\Associations\UrlAssociations\ssh\UserChoice", "ProgId"),
    }


@contextmanager
def installed(reference):
    if not WIN or not window_check.hosted():
        raise RuntimeError("MSI requires a new Windows hosted runner")
    binary = Path(os.environ["LOCALAPPDATA"]) / "Nexterm/nexterm.exe"
    config = window_check.config()
    initial = registration()
    if (binary.parent.exists() or config.parent.exists() or shortcut() is not None
            or any(value is not None for key, value in initial.items() if key != "default")):
        raise RuntimeError("disposable account already contains Nexterm state")
    installer = PROJECT / "dist" / f"Nexterm-{VERSION}-windows-x64.msi"

    def change(action):
        subprocess.run(["msiexec.exe", action, installer, "/qn", "/norestart"], check=True, timeout=120)

    change("/i")
    try:
        if binary.read_bytes() != reference.read_bytes():
            raise AssertionError("installed executable differs from verified ZIP")
        target, arguments, directory = shortcut()
        if not (binary.samefile(target) and not arguments and binary.parent.samefile(directory)):
            raise AssertionError("incorrect Start menu target, arguments or working directory")
        current = registration()
        command = current.pop("command")
        if (not command or command.casefold() != f'"{binary}" --uri "%1"'.casefold()
                or current != {"version": VERSION, "application": r"Software\Horbin\Nexterm\Capabilities",
                               "ssh": "Nexterm.SSH", "protocol": "", "default": initial["default"]}):
            raise AssertionError("wrong registration or changed the default SSH application")
        print("PASS installed MSI executable, Start menu shortcut and optional SSH registration", flush=True)
        yield binary
        saved = {name: sha256((config.parent / name).read_bytes()).digest()
                 for name in ("profiles.toml", "known_hosts", "language.toml")}
    finally:
        change("/x")
    if binary.exists() or shortcut() is not None or registration() != initial:
        raise AssertionError("uninstall left the app, shortcut or handler registered")
    for name, digest in saved.items():
        if sha256((config.parent / name).read_bytes()).digest() != digest:
            raise AssertionError("uninstall changed a user file")
    print("PASS MSI removal preserved profiles, host trust, language and SSH defaults", flush=True)


async def main():
    if not WIN or not window_check.hosted():
        raise RuntimeError("run only in the disposable Windows installer job")
    with tempfile.TemporaryDirectory(prefix="nexterm-msi-") as tmp:
        root = Path(tmp).resolve()
        # Verify the inventory, revision and hashes before handing the MSI to the OS.
        reference = executable(root, True)
        with installed(reference) as client:
            async with fixture(root):
                await asyncio.to_thread(exercise, client, root, packaged=True, dialogs=False,
                                        clipboard=False, links=False, tray=False)


if __name__ == "__main__":
    with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
        runner.run(main())
