"""Q09. Run the native client continuously on two loopback servers.
Default 72 real hours. Shorter or accelerated runs are explicitly unqualified.
"""
import argparse
import asyncio
from datetime import datetime, timezone
from hashlib import sha256
import os
from pathlib import Path
import random
import shutil
import statistics
import subprocess
import tempfile
import time

from m0 import CARGO, PROJECT, fixture, require_probe
from m4 import prepare
from soak_report import verify


def rss(pid, handle):
    """Current resident bytes, not the process's high-water mark."""
    if os.name != "nt":
        return 1024 * int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)]))
    import ctypes
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD),
                    ("peak", ctypes.c_size_t), ("current", ctypes.c_size_t),
                    ("rest", ctypes.c_size_t * 6)]
    data = Counters()
    data.cb = ctypes.sizeof(data)
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.K32GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters),
                                               wintypes.DWORD]
    if not kernel.K32GetProcessMemoryInfo(int(handle), ctypes.byref(data), data.cb):
        raise ctypes.WinError(ctypes.get_last_error())
    return data.current


def measure(proc):
    return rss(proc.pid, getattr(proc, "_handle", None))


async def wait_for(path, proc):
    deadline = time.monotonic() + 120
    while not path.is_file():
        if proc.poll() is not None:
            raise RuntimeError(f"client exited with {proc.returncode} before {path.name}")
        if time.monotonic() > deadline:
            raise TimeoutError(f"no progress at {path.name}")
        await asyncio.sleep(.2)


async def cycle(root, output, proc, args):
    times = []
    samples = []
    first = None
    start = time.monotonic()
    with (output / "samples.tsv").open("x", encoding="utf-8") as log:
        print("cycle\tutc\telapsed_s\trss_bytes\ttasks\tlive\tsha256", file=log, flush=True)
        for n in range(args.cycles + 1):
            if n:
                due = first + n * args.interval
                while time.monotonic() < due:
                    if proc.poll() is not None:
                        raise RuntimeError("client exited between cycles")
                    await asyncio.sleep(min(5, max(0, due - time.monotonic())))
            name = f"soak-{n}.bin"
            payload = random.Random(4096 + n).randbytes(2 * 1024**2)
            expected = sha256(payload).hexdigest()
            (root / name).write_bytes(payload)
            (root / f"go-{n}").touch()
            idle = root / f"idle-{n}"
            await wait_for(idle, proc)
            if first is None:
                first = time.monotonic()
            tasks = int(idle.read_text())
            assert (root / "remote" / name).read_bytes() == payload
            assert not (root / "second" / "remote" / name).exists()
            assert not list(root.rglob("*.part"))
            events = []
            for base in (root, root / "second"):
                events.extend((base / "events").read_text().splitlines())
            live = events.count("authenticated") - events.count("disconnected")
            assert live == 5 and events.count("shell") == n + 6, (live, events[-10:])
            now = time.monotonic()
            elapsed = now - start
            times.append(elapsed)
            samples.append(measure(proc))
            stamp = datetime.now(timezone.utc).isoformat(timespec="seconds")
            row = f"{n}\t{stamp}\t{elapsed:.2f}\t{samples[-1]}\t{tasks}\t{live}\t{expected}"
            print(row, file=log, flush=True)
            print(row, flush=True)
    (root / "close-all").touch()
    code = await asyncio.to_thread(proc.wait, timeout=90)
    marker = root / "tabs-soak.passed"
    assert not code and marker.is_file()
    for base in (root, root / "second"):
        events = (base / "events").read_text().splitlines()
        assert events.count("authenticated") == events.count("disconnected")
    notes = [marker.read_text(encoding="utf-8")]
    notes.append("Initial scrollback on persistent panes: " +
                 ("180 fixture lines per pane" if args.warm_history else "none requested"))
    notes.append(f"Measured duration {times[-1]-times[0]:.1f} s, interval {args.interval} s, warmup 0")
    if args.cycles >= 12:
        low = statistics.median(samples[1:7])
        high = statistics.median(samples[-6:])
        growth = 100 * (high / low - 1)
        notes.append(f"First six and last six RSS medians {low:.0f}, {high:.0f} bytes, {growth:+.3f}%")
    diagnostic = args.debug or args.cycles < 72 or args.interval != 3600
    if diagnostic:
        notes.append("Shorter diagnostic run only. Does not meet the Q09 72-hour duration.")
    # Save the actual result before evaluating limits. A missed hour or a
    # failed memory threshold must leave a usable summary for diagnosis.
    (output / "summary.txt").write_text("\n".join(notes) + "\n", encoding="utf-8")
    print("\n".join(notes), flush=True)
    result = verify(output)
    if not diagnostic and result["status"] != "PASS":
        raise RuntimeError("missing measurements for the full 72-hour Q09 run")
    print("Q09", result["status"], flush=True)


async def check(args):
    target = Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve()
    binary = target / ("debug" if args.debug else "release") / ("nexterm.exe" if os.name == "nt" else "nexterm")
    stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    output = target / "q09" / stamp
    output.mkdir(parents=True)
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=PROJECT, text=True).strip()
    print("Run", output, "from", head, flush=True)
    (output / "build.txt").write_text(f"{head}\n{sha256(binary.read_bytes()).hexdigest()}\n")
    with tempfile.TemporaryDirectory(prefix="nexterm-q09-") as name:
        root = Path(name).resolve()
        second = root / "second"
        second.mkdir()
        # Copy the smoke binary to allow parallel release builds. No test
        # keys or uploads leave these two temporary roots.
        smoke = Path(shutil.copy2(binary, root / binary.name))
        async with fixture(root, write_delay=.016), fixture(second, write_delay=.016):
            prepare(root, False)
            if args.warm_history:
                (root / "warm-history").touch()
            (root / "rounds").write_text(str(args.cycles))
            with (output / "client.log").open("wb") as log:
                proc = subprocess.Popen([smoke, "--tabs-soak", root, output], stdout=log, stderr=log,
                                        env=dict(os.environ, NEXTERM_SMOKE_BACKGROUND="1"))
            try:
                await cycle(root, output, proc, args)
            finally:
                if proc.poll() is None:
                    proc.kill()
                    await asyncio.to_thread(proc.wait)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prebuilt", action="store_true", help="reuse release ui-smoke")
    parser.add_argument("--debug", action="store_true", help="diagnostic only")
    parser.add_argument("--warm-history", action="store_true",
                        help="pre-scroll the four non-reconnecting sessions once before cycle 0")
    parser.add_argument("--cycles", type=int, default=72)
    parser.add_argument("--interval", type=int, default=3600, help="seconds between cycle starts")
    options = parser.parse_args()
    if not 1 <= options.cycles <= 240 or not 10 <= options.interval <= 3600:
        parser.error("Use 1–240 cycles, with intervals of 10–3600 seconds")
    if options.prebuilt and options.debug:
        parser.error("--prebuilt requires release mode")
    if not options.prebuilt:
        subprocess.run([CARGO, "build", *([] if options.debug else ["--release"]), "--locked", "--features", "ui-smoke"],
                       cwd=PROJECT, check=True)
    if not options.debug:
        require_probe(Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve())
    with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
        runner.run(check(options))
