"""Exercise Windows file dialogs belonging to the disposable packaged process."""
import ctypes
from ctypes import wintypes as win
import os
import time

import window_check


class Dialogs:
    def __init__(self, window):
        if not window_check.hosted() or os.name != "nt":
            raise RuntimeError("file dialogs require a disposable Windows runner")
        self.proc = window.proc
        self.api = api = window.api
        self.visitor = ctypes.WINFUNCTYPE(win.BOOL, win.HWND, win.LPARAM)
        api.EnumChildWindows.argtypes = [win.HWND, self.visitor, win.LPARAM]
        api.GetClassNameW.argtypes = [win.HWND, win.LPWSTR, ctypes.c_int]
        api.GetDlgCtrlID.argtypes = [win.HWND]
        api.GetParent.argtypes = [win.HWND]
        api.GetParent.restype = win.HWND
        api.SendMessageTimeoutW.argtypes = [win.HWND, win.UINT, win.WPARAM, win.LPARAM,
                                            win.UINT, win.UINT, ctypes.POINTER(ctypes.c_size_t)]
        api.SendMessageTimeoutW.restype = win.LPARAM

    def owned(self, hwnd):
        pid = win.DWORD()
        self.api.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        return pid.value == self.proc.pid and self.proc.poll() is None and self.api.IsWindowVisible(hwnd)

    def kind(self, hwnd):
        name = ctypes.create_unicode_buffer(128)
        self.api.GetClassNameW(hwnd, name, len(name))
        return name.value

    def children(self, parent=None):
        found = []

        @self.visitor
        def visit(hwnd, _):
            if self.owned(hwnd):
                found.append(hwnd)
            return True

        if parent is None:
            self.api.EnumWindows(visit, 0)
        else:
            self.api.EnumChildWindows(parent, visit, 0)
        return found

    def post(self, hwnd, msg):
        if not self.owned(hwnd) or not self.api.PostMessageW(hwnd, msg, 0, 0):
            raise RuntimeError("file dialog no longer belongs to the test window")

    def choose(self, wait, paths=()):
        found = []

        def opened():
            found[:] = [h for h in self.children() if self.kind(h) == "#32770"]
            return len(found) == 1

        wait("Observed native file dialog", opened)
        dlg, = found
        time.sleep(.6)
        if not paths:
            self.post(dlg, 0x10)  # WM_CLOSE, cancel without choosing anything
        else:
            children = self.children(dlg)
            edits = [h for h in children if self.kind(h) == "Edit"
                     and self.kind(self.api.GetParent(h)) == "ComboBox"]
            buttons = [h for h in children if self.kind(h) == "Button" and self.api.GetDlgCtrlID(h) == 1]
            if len(edits) != 1 or len(buttons) != 1:
                roles = [(self.kind(h), self.api.GetDlgCtrlID(h)) for h in children]
                raise RuntimeError(f"expected one file name input and OK button, got {roles}")
            # FileOpenDialog accepts quoted absolute names for multi-select.
            value = str(paths[0]) if len(paths) == 1 else " ".join(f'"{p}"' for p in paths)
            data = ctypes.create_unicode_buffer(value)
            reply = ctypes.c_size_t()
            if not self.owned(edits[0]) or not self.api.SendMessageTimeoutW(
                    edits[0], 0xC, 0, ctypes.addressof(data), 2, 3000, ctypes.byref(reply)) or not reply.value:
                raise RuntimeError("failed to fill the native file name field")
            time.sleep(.3)
            self.post(buttons[0], 0xF5)  # BM_CLICK
        wait("File dialog closed", lambda: not self.owned(dlg))
        time.sleep(.6)


def exercise(window, root, wait):
    dialogs = Dialogs(window)
    remote = root / "remote"
    before = set(remote.iterdir())
    source = remote / "欢迎.txt"
    dest = root / "本地 保存.txt"
    if {f for f in before if f.is_file()} != {source} or len(before) != 3 or dest.exists():
        raise RuntimeError("unexpected native picker fixture")
    # The temporary SFTP root contains two folders followed by one file.
    for cancel in (True, False):
        window.click(window.width - 110, 288)
        dialogs.choose(wait, () if cancel else (dest,))
        if cancel and dest.exists():
            raise AssertionError("save dialog cancel wrote a file")
    wait("Native Save As completed", dest.is_file)
    assert dest.read_bytes() == source.read_bytes()
    samples = root / "native-picker"
    samples.mkdir()
    paths = [samples / name for name in ("empty.txt", "中文 上传.bin", "space file.dat")]
    for i, path in enumerate(paths):
        path.write_bytes(os.urandom(i * 32768))
    for cancel in (True, False):
        window.click(window.width - 48, 94)
        dialogs.choose(wait, () if cancel else paths)
        if cancel and set(remote.iterdir()) != before:
            raise AssertionError("open dialog cancel changed the remote directory")
    wait("Multi-select upload", lambda: all((remote / p.name).is_file() for p in paths))
    assert set(remote.iterdir()) == before | {remote / p.name for p in paths}
    for path in paths:
        assert (remote / path.name).read_bytes() == path.read_bytes()
    print("PASS native cancel, save, multi-select, empty file and UTF-8 binary names", flush=True)
