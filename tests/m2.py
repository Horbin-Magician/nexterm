"""Native terminal exercises. Pass --linux for real Vim, less, top and OpenSSH."""
import argparse
import asyncio
from collections import Counter
from contextlib import asynccontextmanager
import os
from pathlib import Path
import subprocess
import tempfile

from m0 import CARGO, PROJECT, fixture, smoke_output


@asynccontextmanager
async def server(args, root, cache):
    if args.linux:
        from linux_guest import guest
        if args.fullscreen:
            (root / "fullscreen").touch()
        with guest(root, cache, args.qemu, args.fetch, fullscreen=args.fullscreen):
            print("Ready: disposable Linux / OpenSSH on loopback", flush=True)
            yield
    else:
        async with fixture(root):
            yield


async def run(args):
    target = Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve()
    binary = target / ("release" if args.release else "debug") / ("nexterm.exe" if os.name == "nt" else "nexterm")
    output = smoke_output(target, "m2")
    failure = output / "failure.txt"
    failure.unlink(missing_ok=True)
    with tempfile.TemporaryDirectory(prefix="nexterm-m2-") as directory:
        root = Path(directory).resolve()
        async with server(args, root, target / "m2/linux"):
            mode = "--terminal-demo" if args.demo else "--terminal-linux" if args.linux else "--terminal"
            proc = subprocess.Popen([str(binary), mode, str(root), str(output)])
            try:
                code = await asyncio.to_thread(proc.wait, timeout=None if args.demo else 160)
            finally:
                if proc.poll() is None:
                    proc.kill()
                    await asyncio.to_thread(proc.wait)
            if code or not (root / "m2.passed").is_file():
                reason = failure.read_text(encoding="utf-8") if failure.exists() else "no marker"
                raise RuntimeError(f"Native terminal check failed (exit {code}): {reason}")
            if args.demo:
                return
            if args.linux:
                # Downloaded by the client over its already authenticated SFTP channel.
                logins = (root / "console.log").read_bytes().count(b"Accepted publickey for demo ")
                assert logins == 1, f"Expected one OpenSSH login, got {logins}"
                actual = (root / "notes.txt").read_bytes()
                reference = "Nexterm\n中文输入测试\n第一行\n第二行\n".encode()
                assert actual == reference, f"Vim file mismatch (expected {len(reference)} bytes, got {len(actual)})"
                print("PASS: Vim saved exact UTF-8, SFTP verified, less and top interactive")
                if args.fullscreen:
                    assert (root / "nano.txt").read_bytes() == "终端测试 Nano\n".encode()
                    print("PASS: Nano round trip, htop and tmux interactive")
            else:
                events = Counter((root / "events").read_text().splitlines())
                for name in ("connection", "authenticated", "shell", "sftp", "ime-once", "paste-once"):
                    assert events[name] == 1, (name, events)
                assert not events["unexpected-input"]
                print("PASS: composition, selection, paste, zoom, history, offline review")
            print((root / "m2.passed").read_text(encoding="utf-8"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--linux", action="store_true", help="use an isolated QEMU OpenSSH guest")
    parser.add_argument("--fullscreen", action="store_true", help="include real Nano, htop and tmux (M5)")
    parser.add_argument("--release", action="store_true", help="test the optimized binary")
    parser.add_argument("--fetch", action="store_true", help="download missing pinned Alpine test assets")
    parser.add_argument("--qemu", type=Path, help="path to qemu-system-x86_64")
    parser.add_argument("--demo", action="store_true", help="interactive window, no scripted input")
    args = parser.parse_args()
    if args.fullscreen and args.demo:
        parser.error("--fullscreen requires scripted checks")
    if not args.linux and (args.fetch or args.qemu or args.fullscreen):
        parser.error("--fetch, --fullscreen and --qemu apply to --linux")
    subprocess.run([CARGO, "build", "--locked", "--features", "ui-smoke",
                    *(["--release"] if args.release else [])], cwd=PROJECT, check=True)
    with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
        runner.run(run(args))
