"""M4 native GPUI tests using two disposable loopback hosts or a Linux guest."""
import argparse
import asyncio
from collections import Counter
from contextlib import asynccontextmanager
import json
import os
from pathlib import Path, PurePosixPath
import random
import subprocess
import tempfile
import tomllib
from uuid import uuid4

from m0 import CARGO, PROJECT, fixture, smoke_output
from m3 import digest, verify


@asynccontextmanager
async def servers(root, args, target):
    if args.linux:
        from linux_guest import guest
        with guest(root, target / "m2/linux", args.qemu, args.fetch):
            yield
    else:
        other = root / "second"
        other.mkdir()
        async with fixture(root, write_delay=0.016), fixture(other, write_delay=0.016):
            yield


def prepare(root, linux):
    second = root if linux else root / "second"
    config = ["schema_version = 1"]
    for label, group, base in (("开发机", "开发环境", root), ("归档节点", "运维", second),
                               ("构建节点", "开发环境", root), ("日志中心", "运维", root)):
        config.extend(["", "[[profiles]]", f'id = "{uuid4()}"', f'name = "{label}"',
                       f'group = "{group}"', 'host = "127.0.0.1"',
                       f'port = {int((base / "port").read_text())}', 'user = "demo"',
                       'auth = "key"', "key_path = " + json.dumps(
                           str((base / "client_key").resolve()), ensure_ascii=False)])
    (root / "profiles.toml").write_text("\n".join(config) + "\n", encoding="utf-8")
    if linux:
        for n in range(2):
            source = root / f"测试 {n}.bin"
            source.write_bytes(random.Random(770+n).randbytes(2 * 1024**2))
            (root / f"sha-{n}").write_text(digest(source))
        return
    for n, base in enumerate([root, second]):
        (base / "部署 包.bin").write_bytes(random.Random(400+n).randbytes(12 * 1024**2))
        (base / "remote" / "docs" / "版本.txt").write_text(f"before-{n}", encoding="utf-8")
        (base / "remote" / "docs" / "构建清单.json").write_bytes(b"[]\n")
        (base / "remote" / "docs" / "更新说明.md").write_bytes(b"Build\n" * 128)
    (root / "版本.txt").write_text("after", encoding="utf-8")
    (root / "排队取消.txt").write_bytes(b"must never enter SFTP")
    (root / "说明.txt").write_bytes(b"after collision")
    (root / "关闭取消.txt").write_bytes(b"do not submit")
    (root / "second" / "slow-read").touch()


def check_local(root):
    second = root / "second"
    a, b = root / "remote/docs", second / "remote/docs"
    hashes = [verify(root / "部署 包.bin", a / "部署 包.bin"),
              verify(second / "部署 包.bin", b / "部署 包.bin", second / "下载副本.bin")]
    assert hashes[0] != hashes[1], "same-named transfers crossed connections"
    assert (a / "版本.txt").read_bytes() == b"before-0"
    assert (a / "版本 (1).txt").read_bytes() == b"after"
    assert (b / "版本.txt").read_bytes() == b"before-1"
    assert not (b / "版本 (1).txt").exists()
    assert (a / "说明.txt").read_bytes() == b"after collision"
    # The fixture deliberately refused one cleanup. Only that reported
    # staging file can be left behind, inside this disposable SFTP root.
    orphan = PurePosixPath((root / "reported-orphan").read_text(encoding="utf-8"))
    assert orphan.parent == PurePosixPath("/") and orphan.match(".nexterm-*.part")
    assert list(root.rglob("*.part")) == [root / "remote" / orphan.name]
    assert not (root / "remote/sample.bin").exists()
    for base in [root, second]:
        assert not list((base / "remote").rglob("排队取消.txt"))
        assert not list((base / "remote").rglob("关闭取消.txt"))
        assert not (base / "remote" / "部署 包.bin").exists()
    assert not (root / "remote/logs/部署 包.bin").exists()
    results = [f"SHA-256 host {n+1}  {digest_value}" for n, digest_value in enumerate(hashes)]
    results.append("Server denied cleanup during close. The retained tab reported the exact "
                   "staging file, survived Clear and required a second confirmation.")
    for n, base in enumerate([root, second]):
        events = Counter((base / "events").read_text().splitlines())
        assert events["connection"] == events["disconnected"], events
        assert events["authenticated"] == events["shell"] == events["sftp"], events
        assert not events["unexpected-input"], events
        # Host 1 also rejects a background test login without starting a shell.
        assert events["authenticated"] == (27 if n == 0 else 2), events
        assert events["connection"] == (28 if n == 0 else 2), events
        results.append(f"Host {n + 1} {dict(events)}")
    results.append("Window close drained two active and two waiting transfers across both hosts.")
    data = (root / "session-list.toml").read_bytes()
    assert (root / "secret").read_bytes() not in data and b"PRIVATE KEY" not in data
    assert tomllib.loads(data.decode()) == {"query": "开发", "collapsed": ["运维"]}
    return results


async def launch(binary, root, output, mode, demo=False):
    process = subprocess.Popen([str(binary), mode, str(root), str(output)])
    try:
        code = await asyncio.to_thread(process.wait, timeout=None if demo else 240)
    finally:
        if process.poll() is None:
            process.kill()
            await asyncio.to_thread(process.wait)
    marker = root / f"{mode[2:]}.passed"
    if code or not marker.is_file():
        raise RuntimeError(f"{mode} failed (exit {code})")
    return marker.read_text(encoding="utf-8")


async def run(args):
    target = Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve()
    binary = target / ("release" if args.release else "debug") / ("nexterm.exe" if os.name == "nt" else "nexterm")
    output = smoke_output(target, "m4")
    with tempfile.TemporaryDirectory(prefix="nexterm-m4-") as directory:
        root = Path(directory).resolve()
        async with servers(root, args, target):
            prepare(root, args.linux)
            mode = ("--tabs-demo" if args.demo else "--tabs-linux" if args.linux
                    else "--tabs-bench" if args.bench else "--tabs-lists" if args.lists else "--tabs-check")
            result = await launch(binary, root, output, mode, args.demo)
            if args.demo:
                return
            results = [result]
            if args.lists:
                assert all(not (base / "remote/docs/构建日志-000.txt").exists() for base in (root, root / "second"))
            elif args.bench:
                for base in (root, root / "second"):
                    verify(base / "部署 包.bin", base / "remote/docs/部署 包.bin")
            elif args.linux:
                logins = (root / "console.log").read_bytes().count(b"Accepted publickey for demo ")
                assert logins == 2, logins
                for n in range(2):
                    results.append(f"OpenSSH tab {n+1} SHA-256 " + verify(
                        root / f"测试 {n}.bin", root / f"下载 {n}.bin"))
            else:
                results.extend(check_local(root))
                results.append(await launch(binary, root, output, "--tabs-restore"))
            summary = "\n".join(results)
            print("PASS:", summary)
            (output / f"{mode[2:]}.txt").write_text(summary + "\n", encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--demo", action="store_true", help="interactive loopback sessions")
    modes.add_argument("--linux", action="store_true", help="two independent Linux OpenSSH logins")
    modes.add_argument("--bench", action="store_true", help="five tabs with two simultaneous background uploads")
    modes.add_argument("--lists", action="store_true", help="time 100 tab switches and 100 filters over 640 synthetic results")
    parser.add_argument("--release", action="store_true", help="build and run the optimized ui-smoke binary")
    parser.add_argument("--fetch", action="store_true")
    parser.add_argument("--qemu", type=Path)
    args = parser.parse_args()
    if not args.linux and (args.fetch or args.qemu):
        parser.error("--fetch and --qemu require --linux")
    subprocess.run([CARGO, "build", "--locked", "--features", "ui-smoke", *(["--release"] if args.release else [])], cwd=PROJECT, check=True)
    with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
        runner.run(run(args))
