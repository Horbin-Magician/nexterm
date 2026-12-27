"""Exercise the monitor against a diskless, loopback-only OpenSSH guest."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from m0 import CARGO, PROJECT
from linux_guest import guest


def check(args):
    target = Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve()
    cmd = [CARGO, "test", "-p", "nexterm-session", "--locked", "--test", "linux"]
    subprocess.run(cmd + ["--no-run"], cwd=PROJECT, check=True)
    with tempfile.TemporaryDirectory(prefix="nexterm-linux-") as directory:
        root = Path(directory).resolve()
        with guest(root, target / "m2/linux", args.qemu, args.fetch, python=not args.minimal,
                   shells=args.shells):
            env = dict(os.environ, NEXTERM_LINUX_ROOT=str(root))
            if args.minimal:
                env["NEXTERM_MINIMAL"] = "1"
            if args.shells:
                env["NEXTERM_SHELLS"] = "1"
            subprocess.run(cmd + ["--", "--ignored", "--nocapture"], cwd=PROJECT,
                           env=env, timeout=150, check=True)
            assert (root / "console.log").read_bytes().count(b"Accepted publickey for demo ") == 1


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--fetch", action="store_true")
    parser.add_argument("--qemu", type=Path)
    parser.add_argument("--minimal", action="store_true", help="also check refusal without Python")
    parser.add_argument("--shells", action="store_true",
                        help="exercise Bash/zsh hooks and the SFTP editor before monitoring")
    check(parser.parse_args())
