"""Run the native Release regression suites without using personal SSH data.

The optional --large flag also runs Q08 if the temporary volume has room.
Missing capacity is recorded explicitly. Each workflow can be re-run with
its standalone script and --release. No public network probes are included.
"""
import argparse
import asyncio
import hashlib
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile
import time
import traceback
import sys
from datetime import datetime, timezone

import m0
import m1
import m2
import m3
import m4
import roadmap

SUITES = (
    "m0", "m1", "m2", "m3", "m4", "q06-search", "q06-tabs", "q04-loopback",
    "m5", "m6", "m6-organize", "m6-production", "m7", "m7-mfa", "m7-retry", "m7-outage", "m7-config", "m7-lock",
    "m8-resume", "m8-manage", "m8-pool", "m9", "m9-startup", "m9-events", "m10", "m11-backup", "m11-link",
    "m11-recover", "m11-tray", "m11-language",
)


def metadata(binary):
    def command(*argv):
        return subprocess.check_output(argv, cwd=m0.PROJECT, text=True, stderr=subprocess.DEVNULL).strip()

    dirty = bool(command("git", "status", "--porcelain"))
    info = [
        command("git", "rev-parse", "HEAD") + f" dirty={dirty} release ui-smoke",
        platform.platform() + " " + platform.machine(),
        "logical CPUs " + str(os.cpu_count()),
        "binary sha256 " + hashlib.sha256(binary.read_bytes()).hexdigest(),
        command("rustc", "-V"),
        "Python " + platform.python_version(),
    ]
    try:
        if platform.system() == "Darwin":
            info += [command("sysctl", "machdep.cpu.brand_string", "hw.memsize")]
            info += [line.strip() for line in command("system_profiler", "SPDisplaysDataType").splitlines()
                     if any(k in line for k in ("Resolution:", "UI Looks like:", "Refresh Rate:"))]
        elif platform.system() == "Windows":
            info += [command("powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
                             "(Get-CimInstance Win32_Processor).Name; "
                             "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory; "
                             "Get-CimInstance Win32_VideoController | Select-Object CurrentHorizontalResolution,"
                             "CurrentVerticalResolution,CurrentRefreshRate | ConvertTo-Json -Compress")]
    except (OSError, UnicodeError, subprocess.CalledProcessError):
        info.append("Hardware details not available")
    return "\n".join(info) + "\n"


async def check(suite, *, sparse=False, paced=False):
    options = argparse.Namespace(suite=suite, release=True, demo=False, fetch=False, linux=False,
                                 bench=suite == "q04-loopback", lists=suite == "q06-tabs", fullscreen=False,
                                 large=suite.startswith("q08-"), sparse=sparse, paced=paced,
                                 gib=10 if suite == "q08-10" else 1)
    if suite == "m0":
        return await m0.gui(options)
    if suite in ("m1", "q06-search"):
        return await m1.run(many=suite == "q06-search", release=True)
    if suite == "m2":
        return await m2.run(options)
    if suite in ("m3", "q08-1", "q08-10"):
        return await m3.run(options)
    if suite in ("m4", "q06-tabs", "q04-loopback"):
        return await m4.run(options)
    return await roadmap.check(options)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prebuilt", action="store_true", help="reuse a release build with ui-smoke")
    parser.add_argument("--large", action="store_true", help="include 1 and 10 GiB transfers where space permits")
    parser.add_argument("--paced", action="store_true",
                        help="limit the --large SFTP fixture to 64 MiB/s for slower displays")
    parser.add_argument("--sparse", action="store_true",
                        help="use sparse source and server files for both Q08 sizes")
    parser.add_argument("--only", choices=SUITES, nargs="+", help="limit the window scenarios")
    args = parser.parse_args()
    if args.paced and not args.large:
        parser.error("--paced requires --large")
    if args.sparse and not args.large:
        parser.error("--sparse requires --large")
    if not args.prebuilt:
        subprocess.run([m0.CARGO, "build", "--release", "--locked", "-p", "nexterm-app",
                        "--features", "ui-smoke"], cwd=m0.PROJECT, check=True)
    target = Path(os.getenv("CARGO_TARGET_DIR", m0.PROJECT / "target")).resolve()
    m0.require_probe(target)
    output = target / "desktop" / datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    output.mkdir(parents=True)
    os.environ["NEXTERM_SMOKE_BACKGROUND"] = "1"
    os.environ["NEXTERM_SMOKE_OUTPUT"] = str(output)
    os.environ["CARGO_TARGET_DIR"] = str(output)
    # Keep the tested executable stable while allowing further local builds.
    binary = target / "release" / ("nexterm.exe" if os.name == "nt" else "nexterm")
    (output / "release").mkdir()
    copy = Path(shutil.copy2(binary, output / "release" / binary.name))
    info = metadata(copy)
    print(output, info, flush=True)
    (output / "build.txt").write_text(info, encoding="utf-8")
    items = list(args.only or SUITES)
    sparse = args.sparse
    if args.large:
        free = shutil.disk_usage(tempfile.gettempdir()).free
        sparse = sparse or free < m3.required_space(10, False)
        print(f"Q08 disposable disk {free/1024**3:.1f} GiB free, sparse test files={sparse}", flush=True)
        if args.paced:
            print(f"Q08 SFTP fixture limit {m3.PACED_MIB} MiB/s for both file sizes", flush=True)
        items += ["q08-1", "q08-10"]
    errors = []
    peaks = {}
    with (output / "results.tsv").open("w", encoding="utf-8") as report:
        print("suite\tresult\tseconds", file=report, flush=True)
        for item in items:
            start = time.monotonic()
            print("Starting", item, flush=True)
            result = "PASS"
            try:
                # Use a separate event loop so a failed window can't keep a
                # fixture alive for the next test. m0 launches a subprocess
                # using asyncio and requires Proactor on Windows.
                if (item.startswith("q08-") and shutil.disk_usage(tempfile.gettempdir()).free
                        < m3.required_space(10 if item == "q08-10" else 1, sparse)):
                    result = "SKIP (disk space)"
                else:
                    with asyncio.Runner(loop_factory=None if item == "m0" else asyncio.SelectorEventLoop) as loop:
                        value = loop.run(check(item, sparse=sparse, paced=args.paced))
                    if item.startswith("q08-"):
                        if not value:
                            raise RuntimeError("Missing process memory measurement")
                        peaks[item] = value
            except Exception:
                errors.append(item)
                result = "FAIL"
                traceback.print_exc()
                for failure in output.glob("*/failure.txt"):
                    if failure.stat().st_mtime >= time.time() - (time.monotonic() - start) - .2:
                        print(failure.parent.name, failure.read_text(encoding="utf-8")[:300], file=sys.stderr)
            line = f"{item}\t{result}\t{time.monotonic()-start:.2f}"
            print(line, file=report, flush=True)
            print(line, flush=True)
    if len(peaks) == 2:
        extra = peaks["q08-10"] - peaks["q08-1"]
        line = f"Q08 peak delta {extra:.3f} MiB, pass={extra <= 100}"
        print(line)
        (output / "q08" / "summary.txt").write_text(line + "\n", encoding="ascii")
        if extra > 100:
            errors.append("Q08")
    if errors:
        raise SystemExit("Failed suites: " + ", ".join(errors))


if __name__ == "__main__":
    main()
