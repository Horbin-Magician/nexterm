"""Confirm CLI selection and exercise SSH/SFTP using OS events, with no personal data.

Only the instrumented build can run locally. The normal ZIP runs in a new
GitHub-hosted job, after the archive and its exact contents are checked.
"""
import argparse
import asyncio
from hashlib import sha256
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import tomllib
import uuid
import zipfile

from m0 import PROJECT, fixture

sys.path.insert(0, str(PROJECT / "packaging"))
import window_check

SESSION = "5ef34150-29da-4b05-aad6-9676ab154ec5"
VERSION = tomllib.loads((PROJECT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
WIN = sys.platform == "win32"


def trace(root):
    f = root / "events"
    return f.read_text(encoding="ascii").splitlines() if f.is_file() else []


def executable(root, packaged):
    if packaged:
        if not window_check.hosted():
            raise RuntimeError("packaged test requires a disposable GitHub runner")
        from verify import verify
        dist = PROJECT / "dist"
        verify(dist)
        label = "windows-x64" if WIN else "macos-arm64"
        archive = dist / f"Nexterm-{VERSION}-{label}.zip"
        # Exercise argument quoting and resource lookup on common user paths.
        root = root / "解压 目录"
        root.mkdir()
        if WIN:
            with zipfile.ZipFile(archive) as z:
                z.extractall(root)
            app = root / "Nexterm/nexterm.exe"
        else:
            subprocess.run(["ditto", "-x", "-k", archive, root], check=True)
            app = root / "Nexterm.app/Contents/MacOS/nexterm"
        with zipfile.ZipFile(archive) as z:
            embedded = z.read(app.relative_to(root).as_posix())
        if app.is_symlink() or app.read_bytes() != embedded:
            raise RuntimeError("extracted executable differs from the verified ZIP")
        del embedded
        version = f"Nexterm {VERSION}"
    else:
        target = Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve()
        app = target / "debug" / ("nexterm.exe" if WIN else "nexterm")
        version = f"Nexterm {VERSION} (ui-smoke)"
    if subprocess.check_output([app, "--version"], timeout=15, text=True).strip() != version:
        raise RuntimeError("wrong build for native input test")
    print(version, sha256(app.read_bytes()).hexdigest(), flush=True)
    return app


def listing(downloads):
    # These files can be created by the desktop on initial setup.
    return {f for f in downloads.iterdir()
            if not (f.is_file() and f.name.lower() in {".localized", ".ds_store", "desktop.ini"})}


def prepare(root, packaged):
    (root / "native-input").touch()
    (root / "measure-first-pty").touch()
    token = "00-nexterm-" + uuid.uuid4().hex
    remote = root / "remote" / token
    (root / "remote/docs").rename(remote)
    payload = b"Nexterm\r\n" + os.urandom(192 * 1024)
    file = remote / "readme.md"
    file.write_bytes(payload)

    if packaged:
        cfg = window_check.config().parent
        cfg.mkdir(parents=True, exist_ok=False)
        downloads = Path.home() / "Downloads"
        downloads.mkdir(exist_ok=True)
        args = ["--session", SESSION]
    else:
        cfg = root
        downloads = root / "source"
        downloads.mkdir()
        (root / "request.argv").write_text("--session\n" + SESSION)
        args = ["--native-window", root, root]
    if listing(downloads):
        raise RuntimeError("native test requires an empty download directory")

    port = int((root / "port").read_text())
    hostkey = (root / "server_key.pub").read_text().strip()
    (cfg / "known_hosts").write_text(f"[127.0.0.1]:{port} {hostkey}\n")
    (cfg / "language.toml").write_text('schema_version = 1\n[settings]\nlanguage = "en"\n')
    profiles = (f'schema_version = 1\n[[profiles]]\nid = "{SESSION}"\nname = "Native test"\n'
                f'group = "test"\nhost = "127.0.0.1"\nport = {port}\nuser = "demo"\n'
                f'auth = "key"\nkey_path = {json.dumps(str(root / "client_key"), ensure_ascii=False)}\n').encode()
    (cfg / "profiles.toml").write_bytes(profiles)
    return cfg, args, profiles, downloads / token / file.name, sha256(payload).digest()


def exercise(app, root, packaged, dialogs, clipboard, links, tray):
    if WIN:
        from native_win import Window
    else:
        from native_mac import Window
    cfg, args, profiles, target, digest = prepare(root, packaged)
    if tray:
        with (cfg / "notifications.toml").open("x", encoding="utf-8") as general:
            general.write("schema_version = 1\n[settings]\ntransfers = true\n")
    env = window_check.app_environment()
    if not packaged:
        env["NEXTERM_SMOKE_BACKGROUND"] = "1"
    proc = subprocess.Popen([app, *args], cwd=app.parent, env=env)

    def wait(label, ok):
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline and proc.poll() is None:
            if ok():
                print(label, flush=True)
                return
            time.sleep(.1)
        raise RuntimeError(f"timeout at {label}, events {trace(root)}")

    def preview(window, *, upload):
        scans = trace(root).count("scan-root")
        window.files()
        wait("File manager opened", lambda: trace(root).count("scan-root") > scans)
        time.sleep(1.)
        event = "check-target" if upload else "scan-folder"
        checks = trace(root).count(event)
        window.preview(upload)
        wait("SFTP transfer preview requested", lambda: trace(root).count(event) > checks)
        time.sleep(.8)

    try:
        window = Window(proc, root)
        if trace(root):
            raise AssertionError("CLI selected session connected before Enter")
        if not window.available:
            window.close()
            assert proc.wait(timeout=20) == 0 and not trace(root)
            assert (cfg / "profiles.toml").read_bytes() == profiles
            assert not list((cfg / "runs").glob("*.run"))
            print("PASS ZIP, session selection without login, clean exit")
            print("::notice::SKIP native SSH and transfer. No permission to post input events.")
            return
        if WIN:
            window.check_caption()
        window.key("enter")
        wait("SSH authenticated, PTY and SFTP opened",
             lambda: {"shell", "authenticated", "sftp"}.issubset(trace(root)))
        time.sleep(.75)
        if WIN:
            window.check_caption()
        if tray:
            window.tray(wait)
        window.text("echo m1-only-once")
        window.key("enter")
        wait("Terminal input delivered", lambda: "single-command" in trace(root))
        initial = (root / "initial-pty").read_text(encoding="ascii")
        changed = root / "resized-pty"
        current = changed.read_text(encoding="ascii") if changed.exists() else initial
        print(f"SSH PTY on login {initial}, after first command {current}", flush=True)
        if current != initial:
            raise AssertionError("SSH PTY opened before the correct viewport was available")
        if clipboard:
            import native_clipboard
            native_clipboard.exercise(window, wait, lambda: trace(root))
        if dialogs:
            if WIN:
                import native_dialogs as panels
            else:
                import native_mac_panels as panels
            panels.exercise(window, root, wait, lambda: trace(root))
        preview(window, upload=False)
        if target.parent.exists():
            raise AssertionError("download before confirmation")
        window.confirm()
        wait("SFTP directory download", target.is_file)
        if sha256(target.read_bytes()).digest() != digest:
            raise AssertionError("downloaded contents differ")
        print("Downloaded SHA-256", digest.hex(), flush=True)
        time.sleep(.8)
        window.key("escape")
        window.key("escape")
        # Keep the original under a new name. The only local row now
        # contains exactly the fixture just downloaded from this server.
        remote = root / "remote" / target.parent.name
        if listing(target.parent.parent) != {target.parent} or set(target.parent.iterdir()) != {target}:
            raise AssertionError("unexpected item in disposable download directory")
        if remote.resolve().parent != (root / "remote").resolve():
            raise AssertionError("unexpected remote directory")
        remote.rename(remote.with_name("source-" + remote.name))
        preview(window, upload=True)
        if remote.exists():
            raise AssertionError("upload before confirmation")
        window.confirm()
        restored = remote / target.name
        wait("SFTP directory upload", restored.is_file)
        if sha256(restored.read_bytes()).digest() != digest:
            raise AssertionError("uploaded contents differ")
        print("Uploaded SHA-256", digest.hex(), flush=True)
        time.sleep(.8)
        window.key("escape")
        window.key("escape")
        if tray:
            import native_win
            native_win.notifications()
        window.text("exit")
        window.key("enter")
        wait("SSH closed", lambda: "disconnected" in trace(root))
        url = f"ssh://demo@127.0.0.1:{int((root / 'port').read_text())}/"
        if links and not WIN:
            window.link(app, url, wait)
        window.close()
        if proc.wait(timeout=20):
            raise RuntimeError("abnormal exit")
        if links and WIN:
            import native_win
            native_win.links(app, root, packaged, env, url)
        events = trace(root)
        for marker in ["connection", "authenticated", "shell", "single-command"]:
            assert events.count(marker) == 1, events
        assert (cfg / "profiles.toml").read_bytes() == profiles
        assert not list((cfg / "runs").glob("*.run"))
        print("PASS native input, one login, SFTP round trip, clean exit, profiles preserved")
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=15)


async def main(packaged, dialogs, clipboard, links, tray):
    if tray and not (WIN and packaged and window_check.hosted()):
        raise RuntimeError("tray input needs a disposable Windows packaged runner")
    if links and not WIN and not clipboard:
        raise RuntimeError("macOS links require --clipboard on the disposable runner")
    if clipboard and not (packaged and window_check.hosted()):
        raise RuntimeError("native clipboard requires a disposable packaged runner")
    if dialogs and not (packaged and window_check.hosted() and (WIN or clipboard)):
        raise RuntimeError("native dialogs require a disposable packaged runner and --clipboard on macOS")
    if not WIN and not (sys.platform == "darwin" and packaged and window_check.hosted()):
        raise RuntimeError("use Windows or a disposable packaged macOS runner")
    with tempfile.TemporaryDirectory(prefix="nexterm-native-") as tmp:
        root = Path(tmp).resolve()
        app = executable(root, packaged)
        async with fixture(root):
            await asyncio.to_thread(exercise, app, root, packaged, dialogs, clipboard, links, tray)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--packaged", action="store_true")
    parser.add_argument("--dialogs", action="store_true", help="also exercise native file dialogs")
    parser.add_argument("--clipboard", action="store_true", help="verify cross-process text on a disposable runner")
    parser.add_argument("--links", action="store_true", help="exercise SSH links without connecting")
    parser.add_argument("--tray", action="store_true", help="exercise the Windows tray callback")
    options = parser.parse_args()
    with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
        runner.run(main(options.packaged, options.dialogs, options.clipboard, options.links, options.tray))
