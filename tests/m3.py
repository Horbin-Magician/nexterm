"""GPUI SFTP checks with disposable loopback credentials and no external hosts."""
import argparse
import asyncio
from collections import Counter
from contextlib import asynccontextmanager
import hashlib
import os
from pathlib import Path
import random
import shutil
import subprocess
import tempfile
import sys
import time
import platform

from m0 import CARGO, PROJECT, fixture, smoke_output
import sparse_fixture

PAYLOAD = "部署 包.bin"
FOLDER = "项目 资料"
LARGE = "大文件.bin"
# Reserve a long enough interval for 100 independent GUI echo samples
# on a slow display. Apply the same rate to both Q08 sizes.
PACED_MIB = 64


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def verify(*paths):
    hashes = [digest(path) for path in paths]
    assert len(set(hashes)) == 1, f"Different SHA-256 for {paths[0].name}: {hashes}"
    return hashes[0]


def required_space(gib, sparse):
    return ((gib + 2) if sparse else (gib * 3 + 1)) * 1024**3


def prepare(root, args):
    if args.large:
        if shutil.disk_usage(root).free < required_space(args.gib, args.sparse):
            raise RuntimeError("Insufficient free temporary space for the large round trip")
        rng = random.Random(334)
        with (root / LARGE).open("xb") as output:
            if args.sparse:
                sparse_fixture.source(output, args.gib * 1024**3)
                return
            for _ in range(args.gib * 1024):
                output.write(rng.randbytes(1024**2))
        return
    (root / PAYLOAD).write_bytes(random.Random(3).randbytes((1 if args.linux else 8) * 1024**2))
    (root / "新说明.txt").write_text("Nexterm M3 · 传输校验\n", encoding="utf-8")
    (root / "空 文件.dat").touch()
    (root / "同名.txt").write_bytes(b"local copy")
    if args.linux:
        (root / "payload-sha256").write_text(digest(root / PAYLOAD), encoding="ascii")
        return
    remote = root / "remote"
    folder = remote / "docs" / FOLDER
    (folder / "历史版本").mkdir(parents=True)
    for i in range(160):
        (folder / "历史版本" / f"build-{i:03}.json").write_bytes(b"{}\n")
    (folder / "同名.txt").write_bytes(b"remote copy")
    (folder / "部署说明.md").write_bytes(b"notes\n" * 257)
    (folder / "checksums.sha256").write_bytes(b"0123456789abcdef" * 8)
    (folder / "release.json").write_bytes(b"[]\n")
    (root / "slow-read").touch()
    (root / "pause-once").touch()
    (root / "slow-listing").touch()
    (root / "deny-listing").touch()


@asynccontextmanager
async def server(root, args, target):
    if args.linux:
        from linux_guest import guest
        with guest(root, target / "m2/linux", args.qemu, args.fetch):
            yield
    else:
        peer = sparse_fixture.SparsePeer() if args.large and args.sparse else None
        rate = PACED_MIB * 1024**2 if args.large and args.paced else 0
        async with fixture(root, write_delay=0 if args.large else 0.006, sparse_peer=peer,
                           sftp_bytes_per_sec=rate):
            yield peer


def check_local(root):
    remote = root / "remote"
    folder = remote / "docs" / FOLDER
    assert not (remote / PAYLOAD).exists(), "retry changed destination after navigation"
    assert (folder / "同名.txt").read_bytes() == b"remote copy"
    assert (root / "同名.txt").read_bytes() == b"local copy"
    assert (folder / "同名 (1).txt").read_bytes() == b"local copy"
    assert (root / "下载 副本.txt").read_bytes() == b"remote copy"
    assert (folder / "新说明.txt").read_bytes() == (root / "新说明.txt").read_bytes()
    assert (remote / "commit.txt").read_bytes() == b"commit"
    verify(root / "interrupted.bin", remote / "interrupted.bin")
    verify(root / "pending.txt", remote / "pending.txt")
    expected = (root / "reported-orphans").read_text(encoding="utf-8").splitlines()
    parts = ["/" + path.name for path in remote.glob("*.part")]
    assert len(parts) == 2 and sorted(parts) == sorted(expected), (parts, expected)
    assert len(list(root.rglob("*.part"))) == len(parts), "unreported temporary file"
    print("0 B SHA-256", verify(root / "空 文件.dat", folder / "空 文件.dat", root / "empty.dat"))
    print("8 MiB SHA-256", verify(root / PAYLOAD, folder / PAYLOAD, root / "download.bin"))


def peak_rss_mib(proc):
    """The client process only. GetProcessMemoryInfo includes its GPUI window."""
    if os.name != "nt":
        return None
    import ctypes
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD),
                    ("peak", ctypes.c_size_t), ("rest", ctypes.c_size_t * 7)]

    data = Counters()
    data.cb = ctypes.sizeof(data)
    api = ctypes.WinDLL("kernel32", use_last_error=True)
    api.K32GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
    if not api.K32GetProcessMemoryInfo(int(proc._handle), ctypes.byref(data), data.cb):
        if proc.poll() is not None:
            return None
        raise ctypes.WinError(ctypes.get_last_error())
    return data.peak / 1024**2


async def wait_macos(proc, limit):
    """Reap only this client. Darwin returns resident_size_max in bytes.
    Avoid inheriting the peak of Cargo or an earlier test subprocess.
    """
    deadline = time.monotonic() + limit
    while time.monotonic() < deadline:
        pid, status, usage = os.wait4(proc.pid, os.WNOHANG)
        if pid:
            proc.returncode = os.waitstatus_to_exitcode(status)
            peak = usage.ru_maxrss
            if not 1024**2 < peak < 1024**4:
                raise RuntimeError(f"Invalid macOS peak resident bytes: {peak}")
            return proc.returncode, peak / 1024**2
        await asyncio.sleep(.1)
    raise subprocess.TimeoutExpired(proc.args, limit)


async def wait_client(proc, root, args, output):
    limit = None if args.demo else 3600 if args.large else 180
    if args.large:
        from soak import measure
    if args.large and sys.platform == "darwin":
        done = asyncio.create_task(wait_macos(proc, limit))
    else:
        done = asyncio.create_task(asyncio.to_thread(proc.wait, timeout=limit))
    peak = early = None
    start = time.monotonic()
    samples = ["elapsed_s\tresident_bytes"]
    while not done.done() and not args.demo and (args.large or os.name == "nt"):
        if args.large:
            try:
                resident = measure(proc)
            except (subprocess.CalledProcessError, ProcessLookupError, OSError, ValueError):
                # The last sample can race process exit. Reap the actual
                # child and inspect its status before accepting any result.
                break
            samples.append(f"{time.monotonic()-start:.3f}\t{resident}")
        current = peak_rss_mib(proc)
        if current is not None:
            peak = max(current, peak or 0)
        if args.large and early is None:
            for temp in (root / "remote").glob("*.part"):
                try:
                    if temp.is_file() and temp.stat().st_size >= 64 * 1024**2:
                        early = peak
                except FileNotFoundError:
                    pass
        await asyncio.wait([done], timeout=0.25)
    result = await done
    if args.large:
        (output / "memory.tsv").write_text("\n".join(samples)+"\n", encoding="ascii")
        if sys.platform == "darwin":
            code, peak = result
            return code, early, peak
    return result, early, peak


async def run(args):
    target = Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve()
    mode_name = "release" if args.release else "debug"
    binary = target / mode_name / ("nexterm.exe" if os.name == "nt" else "nexterm")
    output = smoke_output(target, f"q08/{args.gib}GiB" if args.large else "m3")
    with tempfile.TemporaryDirectory(prefix="nexterm-m3-") as directory:
        root = Path(directory).resolve()
        async with server(root, args, target) as sparse_peer:
            prepare(root, args)
            mode = "--file-demo" if args.demo else "--file-linux" if args.linux else "--file-large" if args.large else "--file-check"
            proc = subprocess.Popen([str(binary), mode, str(root), str(output)])
            try:
                code, early, peak = await wait_client(proc, root, args, output)
            finally:
                if proc.poll() is None:
                    proc.kill()
                    await asyncio.to_thread(proc.wait)
            passed = root / "m3.passed"
            if code or not passed.is_file():
                raise RuntimeError(f"SFTP window check failed (exit {code})")
            if args.demo:
                return
            summary = passed.read_text(encoding="utf-8")
            if early:
                summary += f"\nClient peak working set by ~64 MiB uploaded: {early:.1f} MiB"
            if peak is not None:
                summary += f"\nClient peak RSS ({platform.system()}, {mode_name}, GPUI included): {peak:.1f} MiB"
            if args.linux:
                logins = (root / "console.log").read_bytes().count(b"Accepted publickey for demo ")
                assert logins == 1, f"Expected one OpenSSH login, got {logins}"
                summary += "\nOpenSSH SFTP round trip SHA-256 " + verify(root / PAYLOAD, root / "download.bin")
                verify(root / "空 文件.dat", root / "empty.dat")
                assert (root / "notes.txt").read_bytes() == b"Nexterm\n"
            else:
                events = Counter((root / "events").read_text().splitlines())
                expected = 1 if args.large else 4  # data loss, RENAME before/after, explicit reconnects
                for name in ("connection", "authenticated", "shell", "sftp"):
                    assert events[name] == expected, (name, events)
                if args.large:
                    if args.paced:
                        summary += f"\nSFTP test server limited to {PACED_MIB} MiB/s in both directions."
                    assert not list(root.rglob("*.part"))
                    if sparse_peer is not None:
                        summary += "\n" + sparse_peer.check(args.gib * 1024**3)
                    summary += f"\n{args.gib} GiB source / server / download SHA-256 " + verify(
                        root / LARGE, root / "remote" / LARGE, root / "download.bin")
                else:
                    check_local(root)
            print(f"PASS: {summary}")
            (output / (mode[2:] + ".txt")).write_text(summary + "\n", encoding="utf-8")
            return peak


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    backend = parser.add_mutually_exclusive_group()
    backend.add_argument("--linux", action="store_true", help="real internal-sftp in an isolated OpenSSH guest")
    backend.add_argument("--large", action="store_true", help="1 GiB in each direction, needs 4 GiB free")
    parser.add_argument("--paced", action="store_true",
                        help="limit the --large SFTP fixture to 64 MiB/s for slower displays")
    parser.add_argument("--sparse", action="store_true",
                        help="use sparse test files with --large, full SFTP byte count required")
    parser.add_argument("--gib", choices=(1, 10), type=int, default=1)
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--fetch", action="store_true", help="download missing pinned Linux assets")
    parser.add_argument("--qemu", type=Path, help="path to qemu-system-x86_64")
    parser.add_argument("--demo", action="store_true", help="manual file browser in a disposable environment")
    args = parser.parse_args()
    if not args.linux and (args.fetch or args.qemu):
        parser.error("--fetch and --qemu apply to --linux")
    if args.paced and not args.large:
        parser.error("--paced requires --large")
    if args.sparse and not args.large:
        parser.error("--sparse requires --large")
    if args.demo and args.large:
        parser.error("--large cannot be used with --demo")
    subprocess.run([CARGO, "build", "--locked", "--features", "ui-smoke"] + (["--release"] if args.release else []), cwd=PROJECT, check=True)
    with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
        runner.run(run(args))
