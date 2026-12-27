"""Desktop tests for milestones after M4, using only disposable local servers."""
import argparse
import asyncio
from pathlib import Path
import os
import subprocess
import tempfile
import tomllib

from m0 import CARGO, PROJECT, fixture, smoke_output


async def check(args):
    target = Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve()
    binary = target / ("release" if args.release else "debug") / ("nexterm.exe" if os.name == "nt" else "nexterm")
    output = smoke_output(target, args.suite)
    with tempfile.TemporaryDirectory(prefix="nexterm-roadmap-") as directory:
        root = Path(directory).resolve()
        async with fixture(root):
            proc = subprocess.Popen([binary, "--" + args.suite, root, output])
            try:
                code = await asyncio.to_thread(proc.wait, timeout=120)
            finally:
                if proc.poll() is None:
                    proc.kill()
                    await asyncio.to_thread(proc.wait)
            marker = root / (args.suite + ".passed")
            if code or not marker.is_file():
                raise RuntimeError(f"{args.suite} failed, exit {code}")
            if args.suite == "m5":
                prefs = (root / "preferences.toml").read_bytes()
                assert tomllib.loads(prefs.decode())["settings"]["terminal"]["size"] == 17
                assert (root / "secret").read_bytes() not in prefs
                assert b"never-submit" not in prefs
                assert "unexpected-input" not in (root / "events").read_text()
            print("PASS", marker.read_text(encoding="utf-8"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("suite", choices=["m5"])
    parser.add_argument("--release", action="store_true")
    options = parser.parse_args()
    subprocess.run([CARGO, "build", "--locked", "--features", "ui-smoke"] +
                   (["--release"] if options.release else []), cwd=PROJECT, check=True)
    with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
        runner.run(check(options))
