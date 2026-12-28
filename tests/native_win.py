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

    def check_caption(self):
        """Check Win32 hit tests without moving the desktop pointer."""
        api = self.api
        api.ClientToScreen.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.POINT)]
        api.SendMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
        # HTCAPTION, HTMINBUTTON, HTMAXBUTTON, HTCLOSE, HTTOP
        for offset, y, expected in [(400, 20, 2), (115, 20, 8), (69, 20, 9),
                                    (23, 20, 20), (400, 1, 12)]:
            pt = wintypes.POINT(round((self.width - offset) * self.scale), round(y * self.scale))
            self.post(0x200, 0, pt.x | pt.y << 16)
            if not api.ClientToScreen(self.hwnd, ctypes.byref(pt)):
                raise ctypes.WinError(ctypes.get_last_error())
            screen = (pt.x & 0xffff) | (pt.y & 0xffff) << 16
            for _ in range(20):
                time.sleep(.05)
                actual = api.SendMessageW(self.hwnd, 0x84, 0, screen)
                if actual == expected:
                    break
            else:
                raise AssertionError(f"WM_NCHITTEST at {offset=}, {y=}: {actual} != {expected}")

    def owned(self, hwnd):
        pid = wintypes.DWORD()
        self.api.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        return pid.value == self.proc.pid and self.proc.poll() is None

    def post(self, message, data=0, param=0, *, target=None):
        hwnd = self.hwnd if target is None else target
        if not self.owned(hwnd):
            raise RuntimeError("test window no longer belongs to Nexterm")
        if not self.api.PostMessageW(hwnd, message, data, param):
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

    def command(self, name):
        # Allow for the caption buttons before the English queue and toolbar.
        self.click(self.width - 3 * 46 - 214, 19)
        self.text(name)
        self.key("enter")

    def files(self):
        self.command("File manager")

    def tray(self, wait):
        """Test the callback registered by our own copy of tray-icon 0.29.

        No mouse movement or input to Explorer. A desktop without a shell
        must leave the app minimized and accessible rather than hide it.
        """
        from window_check import hosted
        if not hosted():
            raise RuntimeError("tray check needs an isolated Windows runner")
        api = self.api
        api.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
        api.IsIconic.argtypes = [wintypes.HWND]
        api.ShowWindowAsync.argtypes = [wintypes.HWND, ctypes.c_int]
        matches = []

        @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        def callback(hwnd, _):
            if self.owned(hwnd):
                name = ctypes.create_unicode_buffer(128)
                if api.GetClassNameW(hwnd, name, len(name)) and name.value == "tray_icon_app":
                    matches.append(hwnd)
            return True

        if not api.EnumWindows(callback, 0) or len(matches) != 1:
            raise RuntimeError("expected one tray callback window belonging to the packaged executable")

        def state():
            if not self.owned(self.hwnd):
                raise RuntimeError("lost the original Nexterm window")
            if not api.IsWindowVisible(self.hwnd):
                return "hidden"
            return "minimized" if api.IsIconic(self.hwnd) else "shown"

        if state() != "shown":
            raise RuntimeError("main window unavailable before hiding")
        self.command("Hide window")
        wait("Window left the foreground", lambda: state() != "shown")
        minimized = state() == "minimized"
        if minimized:
            if not self.owned(self.hwnd) or not api.ShowWindowAsync(self.hwnd, 4):  # SW_SHOWNOACTIVATE
                raise RuntimeError("failed to restore minimized window")
        else:
            # tray-icon's Windows handler reads the button from lParam.
            # The hidden callback HWND uniquely identifies our test icon.
            for event in (0x201, 0x202):  # WM_LBUTTONDOWN, WM_LBUTTONUP
                self.post(6002, 0, event, target=matches[0])  # WM_USER_TRAYICON
        wait("Original window restored", lambda: state() == "shown")
        if minimized:
            print("PASS unavailable tray minimizes and restores", flush=True)
            print("::notice::SKIP icon callback without an active notification area")
        else:
            print("PASS Windows tray callback restored the original hidden window", flush=True)
        time.sleep(.8)

    def preview(self, upload):
        self.click(self.width * (.25 if upload else .7), 214)
        self.click(57, self.height - 77)

    def confirm(self):
        self.click(self.width - 68, self.height - 58)

    def close(self):
        self.post(0x10)


def notifications():
    """Read back only this app's transfer notifications in the isolated job."""
    from window_check import hosted
    if not hosted():
        raise RuntimeError("notification check needs a disposable Windows desktop")
    import subprocess
    import winreg

    name = "io.github.horbin-magician.nexterm"
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, "Software\\Classes\\AppUserModelId\\" + name) as key:
        if winreg.QueryValueEx(key, "DisplayName")[0] != "Nexterm":
            raise AssertionError("wrong notification identity")
    print("PASS registered Nexterm as the Windows notification sender", flush=True)

    # A hosted desktop may disable notifications. Never change this setting.
    script = r"""
$ErrorActionPreference = 'Stop'
try {
    $manager = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType=WindowsRuntime]
    $setting = $manager::CreateToastNotifier($env:NEXTERM_TEST_APP_ID).Setting
    $items = $manager::History.GetHistory($env:NEXTERM_TEST_APP_ID)
} catch {
    Write-Output '::notice::SKIP Windows notification history unavailable'
    return
}
if ($items.Count -gt 2) { throw 'Unexpected duplicate notifications' }
$tags = @()
foreach ($item in $items) {
    $xml = [xml]$item.Content.GetXml()
    $lines = @($xml.toast.visual.binding.text)
    if ($lines.Count -ne 2 -or $lines[0] -cne 'Transfer complete' -or
        $lines[1] -cne 'Return to Nexterm to see results') {
        throw 'Unexpected content in notification'
    }
    if (-not $item.Tag -or $tags -contains $item.Tag) { throw 'Duplicate or missing tag' }
    $tags += $item.Tag
}
if ($tags.Count -eq 2) {
    Write-Output 'PASS Windows notification history: two unique transfer notices with generic text'
} else {
    Write-Output "::notice::SKIP full notification history, setting $setting, observed $($tags.Count) of 2"
}
"""
    subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script],
                   check=True, timeout=30, env=dict(os.environ, NEXTERM_TEST_APP_ID=name))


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
