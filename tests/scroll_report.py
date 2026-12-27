"""Summarize 30 s line-wheel traces from the standard Q03/Q05 probe."""
import argparse
import bisect
import csv
from pathlib import Path
import sys


def p95(samples):
    return round(sorted(samples)[(len(samples) * 95 + 99) // 100 - 1], 3)


def trace(directory):
    """The fixture starts at the bottom and dispatches three lines per wheel event."""
    def rows(filename):
        with (directory / filename).open(encoding="utf-8") as f:
            return list(csv.DictReader(f, delimiter="\t"))

    wheel = rows("wheel.tsv")
    ticks = [float(i["dispatched_ms"]) for i in wheel]
    accepted = [float(i["generated_ms"]) for i in wheel]
    if not ticks or ticks != sorted(ticks) or accepted != sorted(accepted):
        raise ValueError("missing or unordered wheel events")
    if not all(0 <= first <= sent <= 30_000 for first, sent in zip(accepted, ticks)):
        raise ValueError("wheel time outside the sample")
    # The source can drop ticks while the previous event is pending. These
    # are creation times of dispatched ticks, not a count of every timer wake.
    spacing = [b - a for a, b in zip(accepted, accepted[1:])]
    state = directory / "scroll.txt"
    flags = dict(s.split("=", 1) for s in state.read_text(encoding="utf-8").split()
                 if s.startswith("active_")) if state.exists() else {}

    def measure(filename):
        steps, times = [], []
        for event in rows(filename):
            step, rem = divmod(int(event["offset"]), 3)
            when = float(event["elapsed_ms"])
            if (rem or not 1 <= step <= len(ticks) or when < ticks[step - 1]
                    or steps and (step <= steps[-1] or when < times[-1])):
                raise ValueError(f"unexpected mapping to wheel events in {filename}")
            steps.append(step)
            times.append(when)
        if not steps:
            raise ValueError(f"missing events in {filename}")
        # Cover all dispatched events whose position was reached within the
        # interval, including intermediate offsets coalesced into the next one.
        waits = [times[bisect.bisect_left(steps, i)] - sent
                 for i, sent in enumerate(ticks[:steps[-1]], 1)]
        ages = [when - ticks[step - 1] for when, step in zip(times, steps)]
        return times, waits, ages

    received, to_receiver, _ = measure("received.tsv")
    frames, to_paint, ages = measure("scroll.tsv")
    boundaries = [0, *frames, 30_000]
    cpu = directory / "scroll-cpu.txt"
    return {
        "sample": directory.name,
        "commit": (directory / "build.txt").read_text(encoding="utf-8").split()[0],
        "active_start": flags.get("active_start", ""),
        "active_end": flags.get("active_end", ""),
        "dispatched": len(ticks),
        "accepted_gap_p95_ms": p95(spacing) if spacing else "",
        "dispatch_wait_p95_ms": p95([sent - first for first, sent in zip(accepted, ticks)]),
        "received": len(received),
        "paints": len(frames),
        "reached": len(to_paint),
        "fps": round(len(frames) / 30, 3),
        "longest_ms": round(max(b - a for a, b in zip(boundaries, boundaries[1:])), 3),
        "receiver_p95_ms": p95(to_receiver),
        "paint_age_p95_ms": p95(ages),
        "first_paint_p95_ms": p95(to_paint),
        "one_core_pct": (float(cpu.read_text().split("one_core_pct=")[1])
                         if cpu.exists() else ""),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("samples", nargs="+", type=Path)
    args = parser.parse_args()
    measurements = [trace(path) for path in args.samples]
    writer = csv.DictWriter(sys.stdout, fieldnames=list(measurements[0]),
                            delimiter="\t", lineterminator="\n")
    writer.writeheader()
    writer.writerows(measurements)
