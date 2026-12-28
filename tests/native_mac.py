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
        result = subprocess.run([self.binary, str(self.proc.pid), *args], text=True,
                                stdout=subprocess.PIPE, timeout=30)
        if result.returncode and args[0].startswith("picker-"):
            print(result.stdout, flush=True)
        result.check_returncode()
        return result.stdout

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

    def link(self, app, url, wait):
        import window_check

        # This job already has permission to use the disposable clipboard.
        # Explicitly target the verified app, never the default SSH handler.
        bundle = app.parents[2]
        if not window_check.hosted() or bundle.name != "Nexterm.app":
            raise RuntimeError("link test requires the hosted application bundle")
        if self.call("count").strip() != "1":
            raise RuntimeError("expected the original session window")
        try:
            subprocess.run(["/usr/bin/pbcopy"], input=b"", check=True, timeout=10)
            subprocess.run(["/usr/bin/open", "-a", bundle, url], check=True, timeout=15)
            wait("SSH link opened a second Nexterm window", lambda: self.call("count").strip() == "2")
            time.sleep(.8)
            self.clipboard("all")
            self.clipboard("copy")
            if subprocess.check_output(["/usr/bin/pbpaste"], timeout=10) != b"127.0.0.1":
                raise AssertionError("expected link host in the focused field")
            print("PASS macOS URL event opened a separate form with the expected host", flush=True)
        finally:
            subprocess.run(["/usr/bin/pbcopy"], input=b"", check=True, timeout=10)
