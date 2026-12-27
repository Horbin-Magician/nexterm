"""Window messages to the single disposable Nexterm window, never global input."""
import ctypes
from ctypes import wintypes
import os
import time

from window_check import owned_win


class Window:
    available = True

    def __init__(self, proc, root):
        self.proc = proc
        user = ctypes.WinDLL("user32", use_last_error=True)
        # Coordinate conversion is limited to this Python thread.
        user.SetThreadDpiAwarenessContext.argtypes = [ctypes.c_void_p]
        user.SetThreadDpiAwarenessContext.restype = ctypes.c_void_p
        user.SetThreadDpiAwarenessContext(-4)
        self.api, self.hwnd, w, h = owned_win(proc)
        self.api.GetDpiForWindow.argtypes = [wintypes.HWND]
        self.scale = self.api.GetDpiForWindow(self.hwnd) / 96
        if os.getenv("NEXTERM_SMOKE_COMPACT"):
            border = wintypes.RECT()
            user.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
            user.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.c_int, ctypes.c_int,
                                          ctypes.c_int, ctypes.c_int, wintypes.UINT]
            if not user.GetWindowRect(self.hwnd, ctypes.byref(border)):
                raise ctypes.WinError(ctypes.get_last_error())
            width = round(1024 * self.scale) + border.right - border.left - w
            height = round(653 * self.scale) + border.bottom - border.top - h
            # Keep position, stacking order and activation unchanged.
            if not user.SetWindowPos(self.hwnd, None, 0, 0, width, height, 0x02 | 0x04 | 0x10):
                raise ctypes.WinError(ctypes.get_last_error())
            self.api, self.hwnd, w, h = owned_win(proc)
            if abs(w - 1024 * self.scale) > 1 or abs(h - 653 * self.scale) > 1:
                raise AssertionError("wrong compact client dimensions")
        self.width, self.height = w / self.scale, h / self.scale
        if not (760 <= self.width <= 1140 and 550 <= self.height <= 720):
            raise ValueError("unexpected client size")
        print(f"Client {self.width}x{self.height} at {self.scale}x", flush=True)

    def post(self, message, data=0, param=0):
        pid = wintypes.DWORD()
        self.api.GetWindowThreadProcessId(self.hwnd, ctypes.byref(pid))
        if pid.value != self.proc.pid or self.proc.poll() is not None:
            raise RuntimeError("test window no longer belongs to Nexterm")
        if not self.api.PostMessageW(self.hwnd, message, data, param):
            raise ctypes.WinError(ctypes.get_last_error())

    def key(self, name):
        code, scan = {"enter": (13, 28), "escape": (27, 1), "down": (40, 80),
                      "tab": (9, 15), "space": (32, 57)}[name]
        param = 1 | scan << 16 | (int(name == "down") << 24)
        self.post(0x100, code, param)
        self.post(0x101, code, 0xC0000000 | param)
        time.sleep(.28)

    def text(self, value):
        for ch in value:
            self.post(0x102, ord(ch), 1)
        time.sleep(.3)

    def clipboard(self, action):
        # No global modifier state. Reach Copy, Paste and Select All from
        # the terminal context menu using only this window's event queue.
        self.click(160, 162, right=True)
        for _ in range({"copy": 1, "paste": 2, "all": 3}[action]):
            self.key("down")
        self.key("enter")

    def click(self, x, y, *, right=False):
        if not (0 <= x < self.width and 0 <= y < self.height):
            raise ValueError("point outside test window")
        at = round(x * self.scale) | round(y * self.scale) << 16
        self.post(0x200, 0, at)
        self.post(0x204 if right else 0x201, 2 if right else 1, at)
        self.post(0x205 if right else 0x202, 0, at)
        time.sleep(.45)

    def files(self):
        # English tab strip: 6 px padding, transfer queue, 3 compact icons.
        self.click(self.width - 214, 19)
        self.text("File manager")
        self.key("enter")

    def preview(self, upload):
        self.click(self.width * (.25 if upload else .7), 214)
        self.click(57, self.height - 77)

    def confirm(self):
        self.click(self.width - 68, self.height - 58)

    def close(self):
        self.post(0x10)


def links(app, root, packaged, env, url):
    """Use the exact --uri argument form checked in the MSI registry test."""
    import subprocess

    for accepted, uri in [(True, url), (False, url + "?command=fixture-invalid")]:
        args = ["--uri", uri]
        if not packaged:
            (root / "request.argv").write_text("\n".join(args))
            args = ["--native-window", root, root]
        proc = subprocess.Popen([app, *args], cwd=app.parent, env=env)
        try:
            window = Window(proc, root)
            window.close()
            if accepted:
                # Closing an externally filled form must prompt about its
                # unsaved state, while a rejected URI leaves a clean form.
                time.sleep(.6)
                if proc.poll() is not None:
                    raise RuntimeError("link did not open a pending profile")
                window.key("escape")
                window.close()
                time.sleep(.4)
                window.key("tab")
                window.key("space")
            if proc.wait(timeout=15):
                raise RuntimeError("abnormal exit after link")
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=10)
    print("PASS --uri opens an unsaved draft, cancellation, discard and invalid query rejection", flush=True)
