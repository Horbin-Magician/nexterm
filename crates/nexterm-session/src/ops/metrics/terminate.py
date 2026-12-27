# Use an open PID descriptor throughout the check and signal. No numeric kill
# fallback on older kernels. Only numeric or hexadecimal arguments are sent.
import os
import signal
import sys

pid, birth, boot, name_hex = sys.argv[1:]
pid = int(pid)
if pid <= 1 or not hasattr(os, "pidfd_open") or not hasattr(signal, "pidfd_send_signal"):
    sys.exit(69)
try:
    handle = os.pidfd_open(pid)
    with open("/proc/sys/kernel/random/boot_id", "r") as file:
        if file.read().strip().replace("-", "") != boot:
            sys.exit(65)
    with open("/proc/%d/stat" % pid, "rb") as file:
        raw = file.read(16384)
    head, tail = raw.rsplit(b") ", 1)
    if head.split(b"(", 1)[1].hex() != name_hex or tail.split()[19] != birth.encode("ascii"):
        sys.exit(65)
    if tail.split()[0] in (b"Z", b"X"):
        sys.exit(66)
    signal.pidfd_send_signal(handle, signal.SIGTERM)
except (ProcessLookupError, FileNotFoundError):
    sys.exit(66)
except PermissionError:
    sys.exit(77)
except OSError:
    sys.exit(69)
