"""Exercise Windows file dialogs belonging to the disposable packaged process."""
import ctypes
from ctypes import wintypes as win
import os
from pathlib import Path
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

    def message(self, hwnd, msg, first, second):
        reply = ctypes.c_size_t()
        if not self.owned(hwnd) or not self.api.SendMessageTimeoutW(
                hwnd, msg, first, second, 2, 3000, ctypes.byref(reply)):
            raise RuntimeError("native file name control is unavailable")
        return reply.value

    def filename(self, hwnd):
        value = ctypes.create_unicode_buffer(2048)
        self.message(hwnd, 0xD, len(value), ctypes.addressof(value))  # WM_GETTEXT
        return value.value

    def choose(self, wait, paths=(), *, use_suggestion=False):
        found = []

        def opened():
            found[:] = [h for h in self.children() if self.kind(h) == "#32770"]
            return len(found) == 1

        wait("Observed native file dialog", opened)
        dlg, = found
        time.sleep(.6)
        if not paths and not use_suggestion:
            self.post(dlg, 0x10)  # WM_CLOSE, cancel without choosing anything
        else:
            children = self.children(dlg)
            edits = [h for h in children if self.kind(h) == "Edit"
                     and self.kind(self.api.GetParent(h)) == "ComboBox"]
            buttons = [h for h in children if self.kind(h) == "Button" and self.api.GetDlgCtrlID(h) == 1]
            if len(edits) != 1 or len(buttons) != 1:
                roles = [(self.kind(h), self.api.GetDlgCtrlID(h)) for h in children]
                raise RuntimeError(f"expected one file name input and OK button, got {roles}")
            field, = edits
            if use_suggestion:
                if self.filename(field) not in ("欢迎.txt", "欢迎"):
                    raise AssertionError("unexpected suggested file name")
            else:
                value = str(paths[0]) if len(paths) == 1 else " ".join(f'"{p}"' for p in paths)
                # EM_REPLACESEL sends the edit notification too. Changing the
                # window text alone need not update the shell's file selection.
                data = ctypes.create_unicode_buffer(value)
                self.message(field, 0xB1, 0, -1)  # EM_SETSEL, select all
                self.message(field, 0xC2, 1, ctypes.addressof(data))
                time.sleep(.35)
                found_value = self.filename(field)
                if found_value != value:
                    limit = self.message(field, 0xD5, 0, 0)  # EM_GETLIMITTEXT
                    raise RuntimeError(
                        f"file name input mismatch: wanted {len(value)}, got {len(found_value)}, "
                        f"limit {limit}, prefix={value.startswith(found_value)}"
                    )
            self.post(buttons[0], 0xF5)  # BM_CLICK
        wait("File dialog closed", lambda: not self.owned(dlg))
        time.sleep(.6)


def exercise(window, root, wait, events):
    dialogs = Dialogs(window)
    remote = root / "remote"
    before = set(remote.iterdir())
    source = remote / "欢迎.txt"
    dest = root / "本地 保存.txt"
    if {f for f in before if f.is_file()} != {source} or len(before) != 3 or dest.exists():
        raise RuntimeError("unexpected native picker fixture")
    # The temporary SFTP root contains two folders followed by one file.
    downloads = Path.home() / "Downloads"
    suggested = downloads / source.name
    if suggested.exists() or suggested.is_symlink() or downloads.resolve() != downloads:
        raise RuntimeError("expected a fresh disposable download directory")
    window.click(window.width - 110, 288)
    dialogs.choose(wait)
    if dest.exists() or suggested.exists() or "read-sample" in events():
        raise AssertionError("save dialog cancel started a transfer")
    window.click(window.width - 110, 288)
    dialogs.choose(wait, use_suggestion=True)
    wait("Suggested name downloaded", suggested.is_file)
    assert suggested.read_bytes() == source.read_bytes()
    # Keep the isolated download directory empty for the manager round trip.
    suggested.unlink()
    window.click(window.width - 110, 288)
    dialogs.choose(wait, (dest,))
    wait("Native Save As completed", dest.is_file)
    assert dest.read_bytes() == source.read_bytes()
    assert events().count("read-sample") == 2
    # The Open dialog uses a single edit field for all quoted paths. Keep
    # their combined length small even in a nested runner temp directory.
    samples = root / "p"
    samples.mkdir()
    paths = [samples / name for name in ("0.txt", "中 文.bin", "a b.dat")]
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
