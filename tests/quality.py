"""Native Release probes for Q01–Q05. CPU and RSS are measured externally.

Each cold start has a fresh configuration directory and process. The OS page
cache is not flushed. The idle probe has the native tray enabled and no tabs.
"""
import argparse
import asyncio
from datetime import datetime, timezone
from hashlib import sha256
import os
from pathlib import Path
import platform
import shutil
import statistics
import subprocess
import tempfile
import time

from m0 import CARGO, PROJECT, fixture, probe_compiler, require_probe
from soak import measure


def cpu_seconds(proc):
    """Kernel plus user time accumulated across threads, measured in seconds."""
    if os.name != "nt":
        value = subprocess.check_output(["ps", "-o", "time=", "-p", str(proc.pid)], text=True)
        total = 0.0
        for part in value.strip().split(":"):
            total = 60 * total + float(part)
        return total

    import ctypes
    from ctypes import wintypes
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.GetProcessTimes.argtypes = [wintypes.HANDLE, *([ctypes.POINTER(wintypes.FILETIME)] * 4)]
    times = [wintypes.FILETIME() for _ in range(4)]
    if not kernel.GetProcessTimes(int(proc._handle), *(ctypes.byref(t) for t in times)):
        raise ctypes.WinError(ctypes.get_last_error())
    return sum((t.dwHighDateTime << 32) | t.dwLowDateTime for t in times[2:]) * 1e-7


def wait_started(proc, root, before):
    ready = root / "started.tsv"
    deadline = time.perf_counter() + 25
    while True:
        try:
            # On Windows the rename can be visible before the final delete
            # handle is closed. The timestamp inside is the actual first key.
            record = ready.read_text(encoding="utf-8")
            break
        except (FileNotFoundError, PermissionError) as exc:
            # The process can exit between the attempted read and poll.
            if isinstance(exc, FileNotFoundError) and proc.poll() is not None and not ready.is_file():
                raise RuntimeError(f"client exited before first input, code {proc.returncode}") from exc
            if time.perf_counter() > deadline:
                raise TimeoutError("could not read first input timestamp") from exc
            time.sleep(.005)
    received, width, height, scale, tray = record.strip().split("\t")
    elapsed = (int(received) - before) / 1e6
    if not 0 < elapsed < 25000:
        raise RuntimeError("clock discontinuity during startup")
    return elapsed, width, height, scale, tray


def idle(proc, output):
    time.sleep(60)
    rss = []
    with (output / "idle.tsv").open("w", encoding="utf-8") as log:
        print("elapsed_s\tcpu_s\tresident_bytes", file=log)
        start = time.perf_counter()
        initial = cpu_seconds(proc)
        for index in range(301):
            time.sleep(max(0, start + index - time.perf_counter()))
            if proc.poll() is not None:
                raise RuntimeError("client closed during idle probe")
            rss.append(measure(proc))
            spent = cpu_seconds(proc) - initial
            elapsed = time.perf_counter() - start
            print(f"{elapsed:.6f}\t{spent:.6f}\t{rss[-1]}", file=log, flush=True)
            if index % 60 == 0:
                print(f"Idle {index}s  RSS {rss[-1]}  CPU {spent:.4f}s", flush=True)
    return spent * 100 / elapsed, max(rss)


def launch(binary, output, sample_idle=False):
    with tempfile.TemporaryDirectory(prefix="nexterm-quality-") as path:
        root = Path(path).resolve()
        mode = "--quality-idle" if sample_idle else "--quality-start"
        argv = [binary, mode, root, output]
        before = time.time_ns()
        proc = subprocess.Popen(argv)
        try:
            details = wait_started(proc, root, before)
            result = idle(proc, output) if sample_idle else details
            if proc.wait(timeout=20) or (sample_idle and not (root / "idle.passed").is_file()):
                raise RuntimeError("unexpected exit")
            return result
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()


def prepare(prebuilt=False):
    target = Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve()
    if not prebuilt:
        subprocess.run([CARGO, "build", "--locked", "--release", "--features", "ui-smoke",
                        "--bin", "nexterm", "--example", "key_echo"], cwd=PROJECT, check=True)
    require_probe(target)
    output = target / "quality" / datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    output.mkdir(parents=True)
    binary = output / ("nexterm.exe" if os.name == "nt" else "nexterm")
    shutil.copy2(target / "release" / binary.name, binary)
    probe = "key_echo" + binary.suffix
    shutil.copy2(target / "release" / "examples" / probe, output / probe)
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=PROJECT, text=True).strip()
    dirty = bool(subprocess.check_output(["git", "status", "--porcelain"], cwd=PROJECT))
    focus = "background" if "NEXTERM_SMOKE_BACKGROUND" in os.environ else "foreground"
    meta = (f"{revision} dirty={dirty} release ui-smoke\n{platform.platform()} {platform.machine()}\n"
            f"binary sha256 {sha256(binary.read_bytes()).hexdigest()}\n"
            f"requested window mode {focus}\n{probe_compiler()}\n")
    (output / "build.txt").write_text(meta, encoding="utf-8")
    print(output, meta, flush=True)
    return binary, output


def startup(binary, output):
    samples = []
    with (output / "start.tsv").open("w", encoding="utf-8") as log:
        print("trial\tms\twidth\theight\tscale\ttray", file=log)
        for i in range(5):
            millis, *details = launch(binary, output)
            samples.append(millis)
            print(i + 1, f"{millis:.3f}", *details, sep="\t", file=log, flush=True)
            print(f"First keystroke {i + 1}  {millis:.3f} ms", *details, flush=True)
    median = statistics.median(samples)
    q01 = f"Q01 median={median:.3f}ms max={max(samples):.3f}ms pass={median < 1000}"
    print(q01, flush=True)
    usage, peak = launch(binary, output, sample_idle=True)
    q02 = f"Q02 CPU={usage:.4f}% peak_rss={peak}B pass={usage < 1 and peak < 100_000_000}"
    print(q02, flush=True)
    (output / "summary.txt").write_text(f"{q01}\n{q02}\n", encoding="utf-8")


def with_scroll_cpu(argv, output):
    """Measure client CPU in the interior of the 30 s wheel interval."""
    with subprocess.Popen(argv) as client:
        try:
            deadline = time.perf_counter() + 150
            while time.perf_counter() < deadline and client.poll() is None:
                if (output / "scroll-start").exists():
                    start = time.perf_counter()
                    baseline = cpu_seconds(client)
                    try:
                        client.wait(timeout=29)
                    except subprocess.TimeoutExpired:
                        spent = cpu_seconds(client) - baseline
                        elapsed = time.perf_counter() - start
                        if elapsed < 30 and not (output / "scroll.txt").exists():
                            sample = (f"wall_s={elapsed:.3f} cpu_s={spent:.4f} "
                                      f"one_core_pct={spent / elapsed * 100:.2f}")
                            (output / "scroll-cpu.txt").write_text(sample + "\n")
                            print("Scroll CPU", sample, flush=True)
                    break
                time.sleep(.05)
            status = client.wait(timeout=max(0., deadline - time.perf_counter()))
            if status:
                raise subprocess.CalledProcessError(status, argv)
        finally:
            if client.poll() is None:
                client.kill()


async def terminal(binary, output, probe, *, qemu=None, fetch=False):
    with tempfile.TemporaryDirectory(prefix="nexterm-terminal-") as path:
        root = Path(path).resolve()
        marker = root / (probe + ".passed")
        argv = [binary, "--quality-" + probe, root, output]
        if probe == "echo":
            env = dict(os.environ, NEXTERM_ECHO_FIXTURE="1")
            await asyncio.to_thread(subprocess.run, argv, timeout=75, check=True, env=env)
        elif probe == "linux":
            from linux_guest import guest
            import random
            source = root / "payload.bin"
            data = random.Random(412)
            with source.open("wb") as f:
                for _ in range(64):
                    f.write(data.randbytes(1 << 20))
            digest = sha256(source.read_bytes()).hexdigest()
            (root / "expected").write_text(digest, encoding="ascii")
            with guest(root, output.parents[1] / "m2/linux", qemu, fetch):
                await asyncio.to_thread(subprocess.run, argv, timeout=360, check=True)
            if marker.exists():
                assert (root / "console.log").read_bytes().count(b"Accepted publickey for demo ") == 1
                assert sha256((root / "download.bin").read_bytes()).hexdigest() == digest
        else:
            (root / "quality").touch()
            (root / "preferences.toml").write_text(
                "schema_version = 1\n[settings.terminal]\nhistory = 100000\n")
            async with fixture(root):
                await asyncio.to_thread(with_scroll_cpu, argv, output)
            if marker.is_file():
                tokens = [e for e in (root / "events").read_text().splitlines() if e.startswith("quality-")]
                assert tokens == ["quality-stream", "quality-responsive", "quality-exit"], tokens
        if not marker.is_file():
            reason = output / "failure.txt"
            message = reason.read_text(encoding="utf-8") if reason.exists() else "no marker"
            if probe == "output":
                print((root / "events").read_text(encoding="ascii")[-512:], flush=True)
            raise RuntimeError(f"client did not complete {probe}: {message}")
        message = marker.read_text(encoding="utf-8")
        print(message, flush=True)
        (output / (probe + ".txt")).write_text(message + "\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prebuilt", action="store_true", help="reuse release ui-smoke and key_echo")
    parser.add_argument("--fetch", action="store_true", help="download pinned guest assets for linux")
    parser.add_argument("--qemu", type=Path, help="path to qemu-system-x86_64 for linux")
    parser.add_argument("modes", nargs="*", choices=["startup", "echo", "output", "linux"],
                        default=["startup", "echo", "output"])
    options = parser.parse_args()
    if "linux" not in options.modes and (options.fetch or options.qemu):
        parser.error("--fetch and --qemu require linux")
    exe, directory = prepare(options.prebuilt)
    for mode in options.modes:
        if mode == "startup":
            startup(exe, directory)
        else:
            with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
                runner.run(terminal(exe, directory, mode, qemu=options.qemu, fetch=options.fetch))
