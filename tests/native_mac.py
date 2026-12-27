"""Targeted, permission-checked Core Graphics events on the hosted test runner."""
from pathlib import Path
import subprocess
import time


class Window:
    def __init__(self, proc, root):
        self.proc = proc
        self.tool = Path(__file__).with_suffix(".swift")
        self.binary = root / "native_mac"
        subprocess.run(["xcrun", "swiftc", self.tool, "-o", self.binary], check=True, timeout=90)
        w, h, access = self.call("inspect").strip().split()
        self.width, self.height = float(w), float(h)
        self.available = access == "true"
        print(f"Nexterm client {w}x{h}, Core Graphics permission: {access}", flush=True)
        if not 750 <= self.width <= 1140 or not 540 <= self.height <= 720:
            raise ValueError("unexpected client area")

    def call(self, *args):
        if self.proc.poll() is not None:
            raise RuntimeError("Nexterm exited early")
        return subprocess.check_output([self.binary, str(self.proc.pid), *args], text=True, timeout=30)

    def key(self, name):
        self.call(name)
        time.sleep(.28)

    def clipboard(self, action):
        self.key(action)

    def text(self, value):
        self.key({"echo m1-only-once": "echo", "exit": "exit"}[value])

    def preview(self, upload):
        self.key("local" if upload else "remote")
        self.key("down")
        self.key("confirm")

    def confirm(self):
        self.key("confirm")

    def files(self):
        self.key("files")

    def close(self):
        self.call("close")
