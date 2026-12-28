"""Pick a disposable SSH identity from the official ZIP on a fresh CI desktop."""
import asyncio
from contextlib import contextmanager
import os
from pathlib import Path
import subprocess
import tempfile
import time
import tomllib

from native_window import WIN, executable, fixture, listing, prepare, trace, window_check


@contextmanager
def client(app, args, root):
    if WIN:
        from native_win import Window
    else:
        from native_mac import Window

    proc = subprocess.Popen([app, *args], cwd=app.parent, env=window_check.app_environment())

    def wait(label, check):
        deadline = time.monotonic() + 20
        while proc.poll() is None and time.monotonic() < deadline:
            if check():
                print(label, flush=True)
                return
            time.sleep(.1)
        raise RuntimeError(f"Timeout at {label}, events {trace(root)}")

    try:
        window = Window(proc, root)
        if not window.available:
            raise RuntimeError("native input unavailable")
        if trace(root):
            raise AssertionError("loading a saved profile started a login")
        yield window, wait
        window.close()
        if proc.wait(timeout=20):
            raise RuntimeError("abnormal exit")
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=15)


def choose(window, wait, file):
    if WIN:
        from native_dialogs import Dialogs
        Dialogs(window).choose(wait, (file,) if file else ())
        return
    wait("Key panel opened", lambda: window.call("panel").startswith("open "))
    time.sleep(.7)
    if file is None:
        window.call("picker-cancel")
    else:
        window.call("picker-downloads")
        time.sleep(1.)
        if listing(file.parent) != {file} or file.is_symlink():
            raise RuntimeError("unexpected identity directory contents")
        print(window.call("picker-identity", str(file)), flush=True)
    wait("Key panel closed", lambda: window.call("panel").startswith("closed "))
    time.sleep(.7)


def exercise(root):
    app = executable(root, True)
    cfg, args, original, _, _ = prepare(root, True)
    config = cfg / "profiles.toml"
    directory = root if WIN else Path.home() / "Downloads"
    if directory.resolve() != directory or (not WIN and listing(directory)):
        raise RuntimeError("unexpected disposable directory")
    # Only the ephemeral key for this job's local server is used. No
    # upload action or clipboard operation is performed in this job.
    selected = directory / "测试 身份.key"
    old = root / "client_key"
    fd = os.open(selected, os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0), 0o600)
    try:
        with os.fdopen(fd, "wb") as key:
            key.write(old.read_bytes())
        with client(app, args, root) as (window, wait):
            window.key("tab")
            window.key("tab")
            for n in range(3 if WIN else 1):
                window.key("space")
                choose(window, wait, None)
                if trace(root) or config.read_bytes() != original:
                    raise AssertionError("cancelling the key picker changed the profile or connected")
                print(f"PASS key picker cancellation {n + 1}", flush=True)
            window.key("space")
            choose(window, wait, selected)
            window.key("tab")
            window.key("space")  # Save, never Connect
            wait("Saved the key selection", lambda: config.read_bytes() != original)
            saved = config.read_bytes()
            entry, = tomllib.loads(saved.decode())["profiles"]
            reference, = tomllib.loads(original.decode())["profiles"]
            if not selected.samefile(entry["key_path"]) or entry != dict(reference, key_path=entry["key_path"]):
                raise AssertionError("incorrect identity or unrelated profile changes")
            if trace(root) or b"PRIVATE KEY" in saved or (root / "secret").read_bytes() in saved:
                raise AssertionError("unexpected connection or secret in the profile")
        # Reopening must use the saved path. The original file no longer exists.
        old.unlink()
        with client(app, args, root) as (window, wait):
            window.key("enter")
            wait("SSH logged in with the selected key", lambda: {"shell", "sftp"}.issubset(trace(root)))
            time.sleep(.8)
            window.text("exit")
            window.key("enter")
            wait("SSH closed", lambda: "disconnected" in trace(root))
        events = trace(root)
        for name in ("connection", "authenticated", "shell", "sftp", "disconnected"):
            assert events.count(name) == 1, events
        assert config.read_bytes() == saved and not list((cfg / "runs").glob("*.run"))
        print("PASS native identity selection, saved path, restart and one SSH login", flush=True)
    finally:
        selected.unlink(missing_ok=True)


async def main():
    if not window_check.hosted():
        raise RuntimeError("identity picker requires a disposable hosted runner")
    with tempfile.TemporaryDirectory(prefix="nexterm-identity-") as tmp:
        root = Path(tmp).resolve()
        async with fixture(root):
            await asyncio.to_thread(exercise, root)


if __name__ == "__main__":
    with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
        runner.run(main())
