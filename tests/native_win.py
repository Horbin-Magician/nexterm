"""Window messages to the single disposable Nexterm window, never global input."""
import ctypes
from ctypes import wintypes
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
        code, scan = {"enter": (13, 28), "escape": (27, 1)}[name]
        param = 1 | scan << 16
        self.post(0x100, code, param)
        self.post(0x101, code, 0xC0000000 | param)
        time.sleep(.28)

    def text(self, value):
        for ch in value:
            self.post(0x102, ord(ch), 1)
        time.sleep(.3)

    def click(self, x, y):
        if not (0 <= x < self.width and 0 <= y < self.height):
            raise ValueError("point outside test window")
        at = round(x * self.scale) | round(y * self.scale) << 16
        self.post(0x200, 0, at)
        self.post(0x201, 1, at)
        self.post(0x202, 0, at)
        time.sleep(.45)

    def files(self):
        # English tab strip: 6 px padding, transfer queue, 3 compact icons.
        self.click(self.width - 214, 19)
        self.text("File manager")
        self.key("enter")

    def close(self):
        self.post(0x10)
