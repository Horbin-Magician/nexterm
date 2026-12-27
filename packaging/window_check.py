"""Launch actual release binaries only on disposable GitHub-hosted desktops."""
import os
from pathlib import Path
import subprocess
import sys
import time

HERE = Path(__file__).resolve().parent
WIN = sys.platform == "win32"


def hosted():
    return os.getenv("GITHUB_ACTIONS") == "true" and os.getenv("RUNNER_ENVIRONMENT") == "github-hosted"


def config():
    base = (Path(os.environ["APPDATA"]) / "Nexterm/config" if WIN else
            Path.home() / "Library/Application Support/Nexterm")
    return base / "profiles.toml"


def sample():
    return (HERE.parent / "tests/fixtures/profiles/v1.toml").read_bytes()


def initialize():
    if hosted():
        path = config()
        path.parent.mkdir(parents=True, exist_ok=False)
        with path.open("xb") as out:
            out.write(sample())


def preserved():
    if hosted():
        if config().read_bytes() != sample():
            raise ValueError("user profile modified by launch or installation")
        if list((config().parent / "runs").glob("*.run")):
            raise ValueError("packaged window left a crash marker")
        print("Configuration retained byte-for-byte, no unclean exit marker", flush=True)


def owned_win(proc):
    import ctypes
    from ctypes import wintypes as win

    api = ctypes.WinDLL("user32", use_last_error=True)
    visitor = ctypes.WINFUNCTYPE(win.BOOL, win.HWND, win.LPARAM)
    api.EnumWindows.argtypes = (visitor, win.LPARAM)
    api.GetWindowThreadProcessId.argtypes = (win.HWND, ctypes.POINTER(win.DWORD))
    api.IsWindowVisible.argtypes = (win.HWND,)
    api.GetClientRect.argtypes = (win.HWND, ctypes.POINTER(win.RECT))
    api.PostMessageW.argtypes = (win.HWND, win.UINT, win.WPARAM, win.LPARAM)
    matches = []

    @visitor
    def owned(hwnd, _):
        pid = win.DWORD()
        rect = win.RECT()
        api.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if (pid.value == proc.pid and api.IsWindowVisible(hwnd) and
                api.GetClientRect(hwnd, ctypes.byref(rect)) and rect.right >= 600 and rect.bottom >= 400):
            matches.append((hwnd, rect.right, rect.bottom))
            return False
        return True

    deadline = time.monotonic() + 30
    while proc.poll() is None and time.monotonic() < deadline:
        api.EnumWindows(owned, 0)
        if matches:
            hwnd, width, height = matches[0]
            print(f"Observed Nexterm window {width}x{height}", flush=True)
            time.sleep(1)
            owner = win.DWORD()
            api.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
            if owner.value != proc.pid or proc.poll() is not None:
                raise RuntimeError("packaged window closed unexpectedly")
            return api, hwnd, width, height
        time.sleep(.15)
    raise RuntimeError("packaged app did not show its window")


def check_win(proc):
    import ctypes

    api, hwnd, _, _ = owned_win(proc)
    if not api.PostMessageW(hwnd, 0x0010, 0, 0):  # WM_CLOSE
        raise ctypes.WinError(ctypes.get_last_error())


def app_environment():
    # Only the app directory and the system paths needed by the platform
    # participate. There is no Cargo toolchain, build tree or SSH setup on PATH.
    if WIN:
        system = Path(os.environ["SystemRoot"])
        paths = [system / "System32", system]
    else:
        paths = [Path("/usr/bin"), Path("/bin"), Path("/usr/sbin"), Path("/sbin")]
    env = dict(os.environ, PATH=os.pathsep.join(map(str, paths)))
    for key in ("CARGO_HOME", "RUSTUP_HOME", "SSH_AUTH_SOCK", "SSH_AGENT_PID"):
        env.pop(key, None)
    return env


def exercise(binary):
    if not hosted():
        return
    preserved()
    print("Testing packaged window", binary.name, flush=True)
    env = app_environment()
    proc = subprocess.Popen([binary], cwd=binary.parent, env=env)
    try:
        if WIN:
            check_win(proc)
        else:
            subprocess.run(["xcrun", "swift", str(HERE / "mac_window.swift"), str(proc.pid)],
                           check=True, timeout=90)
        if proc.wait(timeout=20):
            raise RuntimeError("packaged app exited with an error")
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=15)
    preserved()
