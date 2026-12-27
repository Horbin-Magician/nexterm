"""Record independent GPUI runs and compare their geometry and M4 echo latency."""
import argparse
import csv
from hashlib import sha256
import math
import os
from pathlib import Path
from statistics import median
import struct
import subprocess
import sys

PROJECT = Path(__file__).resolve().parents[1]
PHASES = ("idle", "two-uploads")


def verify_build(output):
    # Cargo may reuse an identically named binary when two checkouts share
    # CARGO_TARGET_DIR. Inspect its dep-info before accepting any samples.
    target = Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve()
    deps = (target / "debug/nexterm.d").read_text(encoding="utf-8")
    deps = deps.replace("\\ ", " ").replace("\\", "/")
    entry = (PROJECT / "crates/nexterm-app/src/main.rs").as_posix()
    if entry not in deps:
        raise SystemExit("Binary belongs to another checkout. Use a separate CARGO_TARGET_DIR.")
    frames(output / "local/m0")


def capture(args):
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)

    def run(group, suite, *flags):
        log = output / f"{group}-{suite}{''.join(flags)}.log"
        print(f"{group} / {suite} {' '.join(flags)}", flush=True)
        env = dict(os.environ, NEXTERM_SMOKE_OUTPUT=str(output / group),
                   NEXTERM_SMOKE_BACKGROUND="1", PYTHONUTF8="1")
        with log.open("wb") as stream:
            result = subprocess.run(
                [sys.executable, f"tests/{suite}.py", *flags], cwd=PROJECT,
                env=env, stdout=stream, stderr=subprocess.STDOUT,
            )
        if result.returncode:
            raise SystemExit(f"Failed, see {log}")

    run("local", "m0")
    run("local", "m0", "--gui")
    verify_build(output)
    for suite in ("m1", "m2", "m3", "m4"):
        run("local", suite)
    if args.linux:
        for suite in ("m2", "m3", "m4"):
            run("linux", suite, "--linux")
    if args.large:
        run("large", "m3", "--large")
    for i in range(1, args.rounds + 1):
        run(f"bench{i}", "m4", "--bench")
    finish(output, args.rounds)


def finish(output, rounds):
    frames(output)
    count, _ = summary(output)
    if count != rounds:
        raise ValueError(f"Expected {rounds} rounds, found {count}")
    (output / "complete").write_text(str(count), encoding="ascii")


def samples(path):
    groups = {phase: [] for phase in PHASES}
    with path.open(encoding="utf-8", newline="") as stream:
        for row in csv.DictReader(stream, delimiter="\t"):
            group = groups[row["phase"]]
            ms = float(row["milliseconds"])
            if int(row["index"]) != len(group) or not math.isfinite(ms) or ms < 0:
                raise ValueError(f"Invalid sample in {path}")
            group.append(ms)
    if any(len(group) != 100 for group in groups.values()):
        raise ValueError(f"Expected exactly 100 samples per phase in {path}")
    return {phase: sorted(group)[94] for phase, group in groups.items()}


def summary(root):
    runs = [samples(folder / "m4/tabs-latency.tsv")
            for folder in sorted(root.glob("bench[0-9]*"))
            if folder.is_dir() and folder.name[5:].isdigit()]
    print(f"{root} ({len(runs)} rounds)")
    medians = {}
    for phase in PHASES if runs else ():
        values = [run[phase] for run in runs]
        medians[phase] = median(values)
        print(f"{phase} P95 (ms) {values}, median {medians[phase]:.3f}")
    return len(runs), medians


def frames(root):
    result = {}
    for path in root.rglob("*.png"):
        data = path.read_bytes()
        if data[:8] != b"\x89PNG\r\n\x1a\n":
            raise ValueError(f"Invalid screenshot {path}")
        pixels = struct.unpack(">II", data[16:24])
        layout = path.with_suffix(".layout.tsv").read_text(encoding="utf-8")
        result[path.relative_to(root)] = pixels, layout, sha256(data).digest()
    if not result:
        raise ValueError(f"No captures under {root}")
    return result


def compare(args):
    for root in (args.before, args.after):
        if not (root / "complete").is_file():
            raise SystemExit(f"Incomplete capture {root}")
    count, before = summary(args.before)
    other, after = summary(args.after)
    for root, found in ((args.before, count), (args.after, other)):
        if found != int((root / "complete").read_text(encoding="ascii")):
            raise SystemExit(f"Missing benchmark data in {root}")
    if count != other or (not count and args.latency_only):
        raise SystemExit("Use matching benchmark rounds")
    failed = False
    for phase, baseline in before.items():
        if after[phase] > baseline + max(3.0, baseline * 0.1):
            print(f"Latency regression in {phase}")
            failed = True
    if not args.latency_only:
        left, right = frames(args.before), frames(args.after)
        for key in sorted(left.keys() | right.keys()):
            if key not in left or key not in right or left[key][:2] != right[key][:2]:
                print(f"Check geometry, state or missing capture: {key}")
                failed = True
            elif left[key][2] != right[key][2]:
                # Ports, fingerprints, progress and timing vary. Never silently
                # mask a region that could contain an endpoint or a warning.
                print(f"Review image differences: {key}")
                if key == Path("local/m0/login.png"):
                    failed = True
        print(f"Compared {len(left)} frames")
    if failed:
        raise SystemExit(1)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(required=True)
    record = commands.add_parser("capture")
    record.add_argument("output", type=Path)
    record.add_argument("--linux", action="store_true")
    record.add_argument("--large", action="store_true")
    record.add_argument("--rounds", type=int, default=3)
    record.set_defaults(command=capture)
    check = commands.add_parser("compare")
    check.add_argument("before", type=Path)
    check.add_argument("after", type=Path)
    check.add_argument("--latency-only", action="store_true")
    check.set_defaults(command=compare)
    options = parser.parse_args()
    if getattr(options, "rounds", 0) < 0:
        parser.error("--rounds must be non-negative")
    options.command(options)
