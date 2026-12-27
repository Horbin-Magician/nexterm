"""Exercise native M1 windows across restarts against a disposable loopback peer."""
import argparse
import asyncio
from collections import Counter
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib
import uuid

from m0 import CARGO, PROJECT, fixture, smoke_output


async def launch(exe: Path, step: str, root: Path, output: Path):
    print(f"Opening GPUI window for {step}", flush=True)
    process = subprocess.Popen([str(exe), "--profile-" + step, str(root), str(output)])
    try:
        code = await asyncio.to_thread(process.wait, timeout=None if step == "demo" else 180 if step == "many" else 90)
    finally:
        if process.poll() is None:
            process.kill()
            await asyncio.to_thread(process.wait)
    if code or not (root / f"{step}.passed").exists():
        raise RuntimeError(f"{step} did not finish (exit {code})")


def read_book(root: Path):
    data = (root / "profiles.toml").read_bytes()
    if (root / "secret").read_bytes() in data or b"PRIVATE KEY" in data:
        raise AssertionError("serialized credential in profiles.toml")
    book = tomllib.loads(data.decode("utf-8"))
    assert book["schema_version"] == 1
    profiles = book["profiles"]
    assert len(profiles) == 3
    assert len({p["id"] for p in profiles}) == 3
    for p in profiles:
        assert p.keys() <= {"name", "host", "port", "group", "user", "id", "auth", "key_path"}
        assert p["host"] == "127.0.0.1"
        assert p["port"] == int((root / "port").read_text())
        assert ("key_path" in p) == (p["auth"] == "key")
    return {item["name"]: item for item in profiles}


async def many_profiles(binary, root, output):
    port = (root / "port").read_text()
    entries = ["schema_version = 2"]
    for i in range(1000):
        host = f"edge-{i:04}.test" if i % 2 else f"192.0.2.{i % 100 + 1}"
        entries.extend([
            "[[profiles]]",
            f'id = "{uuid.UUID(int=i+1)}"',
            f'name = "节点 node-{i:04}"',
            f'group = "分组 group-{i // 25:02}"',
            f'host = "{host}"',
            f"port = {port}",
            f'user = "op{i % 10}"',
            'auth = "password"',
            f'[details.{uuid.UUID(int=i+1)}]',
            f'tags = ["fleet-{i % 8}", "基础设施"]',
            f'notes = "值班区 zone-{i % 4}"',
        ])
    (root / "profiles.toml").write_text("\n".join(entries), encoding="utf-8")
    await launch(binary, "many", root, output)
    assert not (root / "events").exists(), "search must not connect"
    rows = (output / "profile-search.tsv").read_text().splitlines()[1:]
    times = sorted(float(row.split("\t")[-1]) for row in rows)
    assert len(times) == 100
    print(f"PASS: profile search, 100 edits, P50 {times[49]}, P95 {times[94]}, max {times[-1]} ms")


async def run(demo=False, demo_check=False, many=False, release=False):
    target = Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve()
    binary = target / ("release" if release else "debug") / ("nexterm.exe" if os.name == "nt" else "nexterm")
    output = smoke_output(target, "m1")
    with tempfile.TemporaryDirectory(prefix="nexterm-m1-") as path:
        root = Path(path).resolve()
        async with fixture(root, write_delay=0.020):
            if many:
                await many_profiles(binary, root, output)
                return
            if demo or demo_check:
                port = (root / "port").read_text()
                key = (root / "server_key.pub").read_text()
                (root / "known_hosts").write_text(f"[127.0.0.1]:{port} {key}", encoding="utf-8")
                await launch(binary, "demo" if demo else "demo-check", root, output)
                if demo_check:
                    records = Counter((root / "events").read_text().splitlines())
                    for name in ("connection", "authenticated", "shell", "sftp", "disconnected"):
                        assert records[name] == 2, (name, records)
                    print("PASS: local demo profile, Enter, exit and reconnect")
                return
            await launch(binary, "save", root, output)
            first = read_book(root)
            assert not (root / "events").exists(), "saving must never dial a host"
            await launch(binary, "run", root, output)
            assert not (root / "remote" / "interrupted.bin").exists()
            assert not list((root / "remote").glob(".nexterm-*.part"))
            original = (root / "sample.bin").read_bytes()
            assert original == (root / "remote" / "sample.bin").read_bytes()
            assert original == (root / "after-reconnect.bin").read_bytes()
            second = read_book(root)
            assert first.keys() == second.keys()
            for name, item in first.items():
                assert item["id"] == second[name]["id"]
            assert first["开发机 Web"]["user"] == "demo"
            assert second["开发机 Web"]["user"] == "edited-user"
            await launch(binary, "check", root, output)
            assert second == read_book(root)
            path = root / "profiles.toml"
            invalid = b"schema_version = 777\nprofiles = []\n"
            path.write_bytes(invalid)
            await launch(binary, "invalid", root, output)
            assert path.read_bytes() == invalid
            records = Counter((root / "events").read_text().splitlines())
            expected = {
                "connection": 9, "begin_auth": 8, "authenticated": 7,
                "shell": 7, "sftp": 7, "single-command": 1, "disconnected": 9,
            }
            for name, count in expected.items():
                assert records[name] == count, (name, count, records)
            print("PASS: persistent profiles, validation, secret isolation and reconnect")
            print("Server counts:", dict(records))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--demo", action="store_true", help="interactive local SSH profile")
    mode.add_argument("--demo-check", action="store_true", help="verify local demo login and reconnect")
    mode.add_argument("--many", action="store_true", help="100 edits over 1,000 synthetic profiles")
    parser.add_argument("--release", action="store_true", help="build and run the optimized ui-smoke binary")
    args = parser.parse_args()
    subprocess.run([CARGO, "build", "--locked", "--features", "ui-smoke", *(["--release"] if args.release else [])], cwd=PROJECT, check=True)
    # On Windows the selector handles our intentional TCP reset without
    # a second shutdown() on an already disconnected Proactor socket.
    with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
        runner.run(run(args.demo, args.demo_check, args.many, args.release))
