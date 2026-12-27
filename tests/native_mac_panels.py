"""Use Nexterm's toolbar and AppKit file panels on a disposable Mac."""
import os
from pathlib import Path
import subprocess
import time

import window_check


def exercise(window, root, wait, events):
    if not window_check.hosted():
        raise RuntimeError("file panels require a disposable runner")

    state = None

    def panel():
        nonlocal state
        current = window.call("panel").strip()
        if current != state:
            print("AppKit panel state", current, flush=True)
            state = current
        return state.split()[0]

    if panel() == "unavailable":
        print("::notice::SKIP file panels. No permission to inspect the application's dialogs.")
        return
    if panel() != "closed":
        raise RuntimeError("expected one regular window before file selection")

    def keys(*actions):
        for action in actions:
            window.key(action)

    def picker(action):
        result = window.call("picker-" + action).strip()
        if result:
            print(result, flush=True)
        time.sleep(.28)

    def opened():
        wait("Observed the app's file dialog", lambda: panel() == "open")
        time.sleep(.7)

    def closed():
        wait("File dialog closed", lambda: panel() == "closed")
        time.sleep(.7)

    remote = root / "remote"
    source = remote / "欢迎.txt"
    before = set(remote.iterdir())
    downloads = Path.home() / "Downloads"
    suggested = downloads / source.name
    if ({f for f in before if f.is_file()} != {source} or len(before) != 3 or
            suggested.exists() or suggested.is_symlink() or downloads.resolve() != downloads):
        raise RuntimeError("unexpected disposable picker fixture")
    # With default 15 pt Menlo a narrow window starts with just the
    # terminal. Distinguish that layout using the actual SSH PTY width.
    cols = int((root / "initial-pty").read_text(encoding="ascii").split("x")[0])
    visible = window.width - 28 - 9.03 * cols > 150
    print(f"AppKit panel test, initial PTY {cols} cols, files visible {visible}", flush=True)
    keys("toolbar")
    if not visible:
        keys("remote", "space")  # Show files
    keys("tab", "tab", "down", "down", "enter")  # Third row, after the two folders
    opened()
    picker("cancel")
    closed()
    if suggested.exists() or "read-sample" in events():
        raise AssertionError("save panel cancel started a transfer")
    keys("escape", "toolbar", "tab", "tab", "down", "down", "enter")
    opened()
    picker("save")
    closed()
    wait("Suggested filename downloaded", suggested.is_file)
    assert suggested.read_bytes() == source.read_bytes() and events().count("read-sample") == 1
    suggested.unlink()
    # A completed download adds a transfer card to the Tab cycle.
    keys("escape", "toolbar", "tab", "space")
    opened()
    picker("cancel")
    closed()
    if set(remote.iterdir()) != before:
        raise AssertionError("open panel cancel changed remote files")
    print("PASS AppKit Save, suggested CJK name and cancellation of both panels", flush=True)

    paths = [downloads / name for name in ("0.txt", "中 文.bin", "a b.dat")]
    for i, path in enumerate(paths):
        with path.open("xb") as f:
            f.write(os.urandom(i * 32768))
    keys("escape", "toolbar", "tab", "space")
    opened()
    # Never click Upload until the OS itself reports just our fixture files.
    try:
        picker("downloads")
        time.sleep(.7)
        picker("all")
        picker("copy")
        selection = window.call("selection", *map(str, paths)).strip()
        if selection != "verified":
            raise RuntimeError(f"unexpected file selection in NSOpenPanel: {selection}")
        picker("upload")
        closed()
        wait("Multi-select upload", lambda: all((remote / p.name).is_file() for p in paths))
        assert set(remote.iterdir()) == before | {remote / p.name for p in paths}
        for path in paths:
            assert (remote / path.name).read_bytes() == path.read_bytes()
            path.unlink()
        print("PASS AppKit multi-select, empty file and UTF-8 binary names", flush=True)
    finally:
        subprocess.run(["/usr/bin/pbcopy"], input=b"", check=True, timeout=10)
    keys("escape")
