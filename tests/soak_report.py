"""Recheck recorded Q09 samples. Never join distinct runs to reach 72 hours."""
import argparse
import csv
from datetime import datetime
from functools import cache
from hashlib import sha256
import math
from pathlib import Path
import random
import re
import statistics


@cache
def expected_digest(cycle):
    # Recreate only the disposable fixture, one 2 MiB file at a time.
    return sha256(random.Random(4096 + cycle).randbytes(2 * 1024**2)).hexdigest()


def rows(path):
    with path.open(encoding="utf-8", newline="") as f:
        return list(csv.DictReader(f, delimiter="\t"))


def verify(path):
    commit, binary = (path / "build.txt").read_text(encoding="utf-8").split()
    if not re.fullmatch("[a-f0-9]{40}", commit) or not re.fullmatch("[a-f0-9]{64}", binary):
        raise ValueError("invalid commit or executable digest")
    summary = (path / "summary.txt").read_text(encoding="utf-8")
    ended = re.search(r"^Sessions:5 -> 0, Tokio tasks before/after: (\d+)/(\d+)$", summary, re.M)
    if not ended or ended[1] != ended[2]:
        raise ValueError("no confirmed return to the initial session and task counts")
    timing = re.search(r"^Measured duration ([\d.]+) s, interval (\d+) s, warmup 0$", summary, re.M)
    if not timing:
        raise ValueError("missing measurement interval")
    interval = int(timing[2])
    data = rows(path / "samples.tsv")
    cycles = len(data) - 1
    if not 1 <= cycles <= 240 or not 10 <= interval <= 3600:
        raise ValueError("invalid cycle count or interval")
    rss, times, utc, tasks = [], [], [], []
    for i, row in enumerate(data):
        if int(row["cycle"]) != i or int(row["live"]) != 5 or row["sha256"] != expected_digest(i):
            raise ValueError(f"bad sequence, live count or file digest in cycle {i}")
        rss.append(int(row["rss_bytes"]))
        times.append(float(row["elapsed_s"]))
        stamp = datetime.fromisoformat(row["utc"])
        if stamp.utcoffset() is None:
            raise ValueError("missing UTC offset")
        utc.append(stamp.timestamp())
        tasks.append(int(row["tasks"]))
    if min(rss) <= 0 or min(tasks) < 0 or not all(math.isfinite(v) and v >= 0 for v in times):
        raise ValueError("invalid RSS, task count or time")
    elapsed = times[-1] - times[0]
    if not math.isclose(elapsed, float(timing[1]), abs_tol=.061):
        raise ValueError("duration differs from the samples")
    for axis in (times, utc):
        for a, b in zip(axis, axis[1:]):
            if b <= a or (interval == 3600 and abs(b - a - interval) >= 120):
                raise ValueError("invalid sample order or missed hourly interval")

    # Early recordings predate per-pane traces. They can still be
    # inspected, but cannot qualify under --require-full.
    per_pane = path / "panes.tsv"
    if per_pane.is_file():
        panes = rows(per_pane)
        if len(panes) != 5 * len(data):
            raise ValueError("missing pane samples")
        for i, pane in enumerate(panes):
            cycle, index = divmod(i, 5)
            if (int(pane["cycle"]) != cycle or int(pane["tab"]) != index + 1
                    or int(pane["login"]) != (cycle + 2 if index == 0 else 1)
                    or int(pane["file_jobs"]) != (min(cycle + 1, 129) if index == 3 else 0)
                    or min(int(pane["columns"]), int(pane["rows"])) < 1 or int(pane["history"]) < 0):
                raise ValueError(f"inconsistent pane {index + 1} in cycle {cycle}")

    within_limit = False
    change = "n/a"
    if cycles >= 12:
        first = statistics.median(rss[1:7])
        last = statistics.median(rss[-6:])
        change = f"{100 * (last / first - 1):+.3f}%"
        if f"First six and last six RSS medians {first:.0f}, {last:.0f} bytes, {change}" not in summary:
            raise ValueError("RSS medians differ from the recorded summary")
        within_limit = 10 * last <= 11 * first
    full = (cycles >= 72 and interval == 3600 and elapsed >= 72 * 3600 and per_pane.is_file()
            and "Shorter diagnostic run" not in summary)
    if full and not within_limit:
        raise ValueError(f"Q09 RSS growth exceeds 10% ({change})")
    return dict(commit=commit[:7], cycles=cycles, interval_s=interval, elapsed_s=round(elapsed, 1),
                panes=per_pane.exists(), tasks_min=min(tasks), tasks_max=max(tasks),
                baseline=int(ended[1]), rss_change=change, status="PASS" if full else "DIAGNOSTIC")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", type=Path, nargs="+")
    parser.add_argument("--require-full", action="store_true", help="reject incomplete or accelerated runs")
    args = parser.parse_args()
    for run in args.runs:
        result = verify(run)
        print(run, *(f"{k}={v}" for k, v in result.items()))
        if args.require_full and result["status"] != "PASS":
            raise SystemExit("This sample is not a complete 72-hour qualification")
