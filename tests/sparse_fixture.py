"""Lower the Q08 fixture's disk budget without skipping a single SFTP byte.

The client reads the source and saves a normal, fully allocated download.
Only the two *test* files (generated source and server) can have holes.
The SHA-256 check reads all three complete files independently.
"""
import os
import random


def enable(file):
    # On APFS, seeking into a fresh file creates a hole. NTFS needs an
    # explicit flag. No pywin32 dependency or volume setting is required.
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes
        import msvcrt

        control = ctypes.WinDLL("kernel32", use_last_error=True).DeviceIoControl
        control.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.LPVOID, wintypes.DWORD,
                            wintypes.LPVOID, wintypes.DWORD, ctypes.POINTER(wintypes.DWORD), wintypes.LPVOID]
        control.restype = wintypes.BOOL
        # winioctl.h, FSCTL_SET_SPARSE = CTL_CODE(FILE_DEVICE_FILE_SYSTEM,49,0,0)
        handle = msvcrt.get_osfhandle(file.fileno())
        size = wintypes.DWORD()
        if not control(handle, 0x900C4, None, 0, None, 0, ctypes.byref(size), None):
            raise ctypes.WinError(ctypes.get_last_error())


def source(file, size):
    enable(file)
    # Data varies with the offset. The very last block contains data too,
    # so the fixture never needs to fake a final size with truncate().
    rng = random.Random(334)
    file.write(rng.randbytes(65536))
    step = 4 * 1024**2
    for end in range(step, size + 1, step):
        file.seek(end - 4096)
        file.write(rng.randbytes(4096))
    assert file.tell() == size


class SparsePeer:
    """A single newly created upload, followed by a download."""

    def __init__(self):
        self.uploaded = 0
        self.downloaded = 0

    def write(self, file, offset, data):
        # A zero-filled hole is equivalent to a write only on a new extent.
        # Reject any gap, rewrite or second upload in this fixture.
        if offset != self.uploaded:
            raise ValueError(f"unexpected SFTP write at {offset}, expected {self.uploaded}")
        if not offset:
            if os.fstat(file.fileno()).st_size:
                raise ValueError("expected an empty staging file")
            enable(file)
        if data != bytes(len(data)):
            file.seek(offset)
            if file.write(data) != len(data):
                raise OSError("short write in sparse test fixture")
        self.uploaded += len(data)
        return len(data)

    def check(self, size):
        if (self.uploaded, self.downloaded) != (size, size):
            raise AssertionError(f"expected {size} bytes each way, got {self.uploaded} / {self.downloaded}")
        return f"Sparse source and server, SFTP payload bytes {self.uploaded} up / {self.downloaded} down"
