"""Desktop tests for milestones after M4, using only disposable local servers."""
import argparse
from contextlib import AsyncExitStack, asynccontextmanager
import asyncio
from pathlib import Path
import os
import re
import json
import uuid
import subprocess
import tempfile
import tomllib

from m0 import CARGO, PROJECT, fixture, smoke_output


@asynccontextmanager
async def silent_peer(root):
    """Stop responding without closing TCP, then accept three silent handshakes."""
    peer = int((root / "port").read_text())
    stall = root / "stall"
    writers = set()
    tasks = set()

    async def client(reader, writer):
        tasks.add(asyncio.current_task())
        writers.add(writer)
        upstream = None
        try:
            if stall.exists():
                with (root / "attempts").open("a") as log:
                    print("stalled", file=log)
                await asyncio.wait_for(reader.read(), 10)
                return
            replies, upstream = await asyncio.open_connection("127.0.0.1", peer)
            writers.add(upstream)

            async def pump(source, sink, incoming):
                try:
                    while data := await source.read(65536):
                        if incoming and stall.exists():
                            (root / "dropped-reply").touch()
                            continue
                        sink.write(data)
                        await sink.drain()
                finally:
                    sink.close()

            await asyncio.gather(pump(reader, upstream, False), pump(replies, writer, True))
        except (ConnectionError, TimeoutError):
            pass
        finally:
            for stream in (writer, upstream):
                if stream:
                    stream.close()
                    writers.discard(stream)
            tasks.discard(asyncio.current_task())

    server = await asyncio.start_server(client, "127.0.0.1", 0)
    async with server:
        (root / "port").write_text(str(server.sockets[0].getsockname()[1]))
        try:
            yield
        finally:
            server.close()
            for writer in tuple(writers):
                writer.close()
            for task in tuple(tasks):
                task.cancel()
            await asyncio.gather(*tasks, return_exceptions=True)


async def interrupt_and_recover(binary, root, output):
    """Kill only the disposable test child, after publication but before SFTP acknowledgement."""
    hold = root / "hold-commit-ack"
    hold.touch()
    argv = [binary, "--m11-recover", root, output]
    child = subprocess.Popen(argv)
    try:
        async with asyncio.timeout(75):
            while not (root / "interrupt-here").exists():
                if child.poll() is not None:
                    raise AssertionError("crash fixture ended before reaching commit")
                await asyncio.sleep(.03)
        assert (root / "remote/sample.bin").read_bytes() == (root / "sample.bin").read_bytes()
        assert len(list((root / "runs").glob("*.run"))) == 1
    finally:
        if child.poll() is None:
            child.kill()
        await asyncio.to_thread(child.wait, timeout=15)
        hold.unlink()
    assert [p.read_bytes() for p in (root / "runs").glob("*.run")] == [b"W"]
    before = (root / "workspaces.toml").read_bytes()
    (root / "preferences.toml").write_text("future or broken")
    (root / "shortcuts.toml").write_text("future or broken")
    (root / "notifications.toml").write_text("future or broken")
    for step in ["safe", "review", "explicit"]:
        (root / "phase").write_text(step)
        if step == "explicit":
            (root / "request.argv").write_text("--safe-mode")
        await asyncio.to_thread(subprocess.run, argv, timeout=55, check=True)
        assert (root / (step+".passed")).exists(), step
        pending = list((root / "runs").glob("*.run"))
        assert len(pending) == (1 if step == "safe" else 0), pending
        assert (root / "workspaces.toml").read_bytes() == before
    events = (root / "events").read_text().splitlines()
    assert events.count("shell") == events.count("connection") == 2, events
    assert events.count("commit-published") == 1 and not any("m9-" in e for e in events)
    report = (root / "report.txt").read_bytes()
    assert b"review=1" in report and b"Interrupted" in report and b"SafeMode" in report
    assert all(v not in report for v in ((root / "secret").read_bytes(), b"127.0.0.1", b"sample.bin",
                                         b"m9-all", b"client_key", b"demo", b"hello", b"ssh-ed25519"))
    # Preserve only this fixture's redacted export. Reject any extra text
    # before writing to the directory collected by CI, even under python -O.
    if not re.fullmatch(
        rb"Nexterm [0-9]+\.[0-9]+\.[0-9]+\n"
        rb"OS=(?:windows|macos) arch=(?:x86_64|aarch64)\n"
        rb"interrupted=1 review=1 tracking=true\nunix_time  event\n"
        rb"[0-9]+  Startup\n[0-9]+  Interrupted\n[0-9]+  SafeMode\n",
        report,
    ):
        raise ValueError("unexpected fields or events in recovery report")
    (output / "diagnostic.txt").write_bytes(report)
    print("PASS M11 forced exit during SFTP rename and broadcast review, safe launch, exact redacted "
          "report, offline split, no replay, explicit safe mode")


async def check(args):
    target = Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve()
    binary = target / ("release" if args.release else "debug") / ("nexterm.exe" if os.name == "nt" else "nexterm")
    output = smoke_output(target, args.suite)
    with tempfile.TemporaryDirectory(prefix="nexterm-roadmap-") as directory:
        root = Path(directory).resolve()
        async with AsyncExitStack() as stack:
            await stack.enter_async_context(fixture(root))
            if args.suite in ("m10", "m6-production"):
                (root / "second").mkdir()
                await stack.enter_async_context(fixture(root / "second"))
            if args.suite == "m11-recover":
                await interrupt_and_recover(binary, root, output)
                return
            if args.suite == "m11-language":
                (root / "source").mkdir(exist_ok=True)
                (root / "remote" / "取消").write_bytes(b"localized content")
                marker = root / "m11-language.passed"
                for tag in ("pl-PL", "zh-CN"):
                    (root / "system-language.txt").write_text(tag)
                    marker.unlink(missing_ok=True)
                    if tag == "zh-CN":
                        (root / "second-start").touch()
                    await asyncio.to_thread(subprocess.run, [binary, "--m11-language", root, output],
                                            timeout=70, check=True)
                    assert marker.is_file(), tag
                    assert tomllib.loads((root / "language.toml").read_text())["settings"]["language"] == "en"
                assert (root / "remote" / "取消").read_bytes() == b"localized content"
                events = (root / "events").read_text().splitlines()
                assert events.count("connection") == events.count("shell") == 1
                print("PASS", marker.read_text(encoding="utf-8"))
                return
            if args.suite == "m11-link":
                legacy = (PROJECT / "tests/fixtures/profiles/v1.toml").read_bytes()
                (root / "profiles.toml").write_bytes(legacy)
                marker = root / "m11-link.passed"
                for kind, argv in [
                    ("form", "--uri\nssh://operator@node.example:2222/"),
                    ("session", "--session\n测试主机"),
                    ("session", "--session\n5ef34150-29da-4b05-aad6-9676ab154ec5"),
                    ("reject", "--uri\nssh://u:fixture-secret@node.example"),
                    ("reject", "ssh://node.example?command=fixture-secret"),
                ]:
                    marker.unlink(missing_ok=True)
                    (root / "link-mode").write_text(kind)
                    (root / "request.argv").write_text(argv, encoding="utf-8")
                    await asyncio.to_thread(subprocess.run, [binary, "--m11-link", root, output],
                                            timeout=50, check=True)
                    assert marker.is_file(), kind
                    assert (root / "profiles.toml").read_bytes() == legacy
                    assert not (root / "events").exists()
                    assert not any(b"fixture-secret" in f.read_bytes() for f in root.glob("*.toml"))
                print("PASS", marker.read_text(encoding="utf-8"))
                return
            if args.suite == "m11-backup":
                legacy = (PROJECT / "tests/fixtures/profiles/v1.toml").read_bytes()
                (root / "profiles.toml").write_bytes(legacy)
            if args.suite in ("m6-organize", "m6-production"):
                entries = ["schema_version = 1"]
                hosts = []
                two_servers = args.suite == "m6-production"
                for number, user in [(7, "demo"), (9, "demo" if two_servers else "rejected")]:
                    server = root / "second" if two_servers and number == 9 else root
                    port = int((server / "port").read_text())
                    key = (server / "server_key.pub").read_text().strip()
                    hosts.append(f"[127.0.0.1]:{port} {key}")
                    entries.extend([
                        "[[profiles]]", f'id = "{uuid.UUID(int=number)}"', 'name = "同名主机"',
                        'group = "初始"', 'host = "127.0.0.1"', f"port = {port}", f'user = "{user}"',
                        'auth = "key"', 'key_path = ' + json.dumps(str(server / "client_key"), ensure_ascii=False)
                    ])
                (root / "known_hosts").write_text("\n".join(dict.fromkeys(hosts)) + "\n", encoding="utf-8")
                (root / "profiles.toml").write_text("\n".join(entries), encoding="utf-8")
            if args.suite == "m6":
                (root / "moving.bin").write_bytes(b"M" * (16 * 1024 * 1024))
            if args.suite == "m7":
                (root / "本地 目录").mkdir()
            if args.suite == "m7-mfa":
                (root / "mfa").touch()
            if args.suite == "m7-outage":
                await stack.enter_async_context(silent_peer(root))
            if args.suite == "m7-config":
                (root / "known_hosts").write_text("demo.example " + (root / "server_key.pub").read_text())
                known_hosts = (root / "known_hosts").read_bytes()
                (root / "config").write_text("""
Host jump
    HostName jump.example
    User demo
    Port 2222
Host lab
    HostName ::1
    User test
    ProxyJump jump
    ServerAliveInterval 15
    Include unsupported
Host lab
    Port 2022
""")
            if args.suite == "m9-events":
                (root / "notifications.toml").write_text("schema_version = 1\n[settings]\nseconds = 1\n")
                (root / "signal-test").touch()
            if args.suite == "m8-pool":
                (root / "files.toml").write_text("schema_version = 1\n[settings]\npaths = {}\nparallel = 2\n")
                (root / "notifications.toml").write_text(
                    "schema_version = 1\n[settings]\ntransfers = true\nfailures = true\n")
                (root / "gate-pool").touch()
                for token in "abc":
                    (root / ("gate-"+token)).touch()
                    (root / (token+".bin")).write_bytes(token.upper().encode() * (3 * 1024**2))
            if args.suite == "m8-resume":
                (root / "upload.bin").write_bytes(bytes(range(256)) * (12 * 4096))
            if args.suite == "m8-manage":
                (root / "notifications.toml").write_text("schema_version = 1\n[settings]\ntransfers = true\n")
                (root / "signal-test").touch()
                (root / "slow-listing").touch()
                sample = root / "source" / "报告 2026"
                (sample / "日志" / "归档").mkdir(parents=True)
                (sample / "日志" / "记录.log").write_text("测试", encoding="utf-8")
                (root / "remote" / "日记.txt").write_text("原始内容", encoding="utf-8")
                listing = root / "remote" / "日志 ' 01"
                (listing / "索引-子目录").mkdir(parents=True)
                # Unique modification times and sizes with different sort orders.
                for i, (name, size) in enumerate([("索引-b", 3), (".索引-c", 1), ("索引-a", 9), ("其他", 2)]):
                    item = listing / name
                    item.write_bytes(bytes([i]) * size)
                    stamp = 1_700_000_000 + 60 * i
                    os.utime(item, (stamp, stamp))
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
            if args.suite == "m8-manage":
                events = (root / "events").read_text().splitlines()
                assert events.count("correct-cd") == 1 and events.count("hook") == 1 and events.count("unhook") == 1
                paths = tomllib.loads((root / "files.toml").read_text(encoding="utf-8"))["settings"]["paths"]
                peer = "demo@127.0.0.1:" + (root / "port").read_text().strip()
                assert paths.get("local") == [] and paths.get(peer) == ["/日志 ' 01"], paths
                assert (listing / "待创建 03.txt").read_bytes() == b""
                assert (listing / ".索引-c").read_bytes() == b"\x01"
                assert "bad-cd" not in events
                remote = root / "remote"
                assert (remote / "日记.txt").read_text(encoding="utf-8") == "另一份"
                assert (remote / "副本.txt").read_bytes() == "修改内容\n第二行".encode()
                assert (remote / "报告 2026" / "日志" / "归档").is_dir()
                assert (remote / "报告 2026" / "日志" / "记录.log").read_text(encoding="utf-8") == "测试"
                assert not list(root.rglob("*.part"))
                assert "unexpected-input" not in (root / "events").read_text()
            if args.suite == "m11-tray":
                events = (root / "events").read_text().splitlines()
                assert events.count("shell") == events.count("connection") == events.count("single-command") == 1
            if args.suite == "m11-update":
                assert not tomllib.loads((root / "updates.toml").read_text())["settings"]["automatic"]
                assert not (root / "events").exists()
            if args.suite == "m11-backup":
                assert (root / "profiles.toml").read_bytes() == legacy
                copies = list(root.glob("profiles.before-*.bak"))
                assert len(copies) == 2
                assert any(f.read_bytes() == legacy for f in copies)
                restored = next(f for f in copies if f.read_bytes() != legacy)
                assert len(tomllib.loads(restored.read_text(encoding="utf-8"))["profiles"]) == 2
                assert b"node.example" not in (root / "test.nxb").read_bytes()
                for f in [*root.glob("*.toml"), *copies, root / "test.nxb"]:
                    assert b"test-backup-passphrase" not in f.read_bytes()
                assert not (root / "events").exists()
            if args.suite == "m5":
                prefs = (root / "preferences.toml").read_bytes()
                style = tomllib.loads(prefs.decode())["settings"]["terminal"]
                assert style["size"] == 17 and style["keywords"] == style["muted_keywords"] == ["later"]
                assert (root / "secret").read_bytes() not in prefs
                assert b"never-submit" not in prefs
                assert "unexpected-input" not in (root / "events").read_text()
            if args.suite == "m6-production":
                profiles = tomllib.loads((root / "profiles.toml").read_bytes().decode())
                assert all(p["name"] == "同名主机" for p in profiles["profiles"])
                assert profiles["details"][str(uuid.UUID(int=9))]["production"]
                for server in (root, root / "second"):
                    events = (server / "events").read_text().splitlines()
                    assert events.count("connection") == events.count("shell") == 1, events
                    assert not any("exec" in v or "all-received-" in v or v == "unexpected-input" for v in events)
            if args.suite == "m6-organize":
                data = (root / "profiles.toml").read_bytes()
                profile_book = tomllib.loads(data.decode())
                assert profile_book["schema_version"] == 2 and len(profile_book["profiles"]) == 2
                assert (root / "secret").read_bytes() not in data
                assert all(entry["group"] == "运维/华东/上海" for entry in profile_book["profiles"])
                assert all(entry["production"] and entry["pinned"] and entry["favorite"]
                           for entry in profile_book["details"].values())
                assert tomllib.loads((root / "recent.toml").read_text())["settings"]["ids"] == [str(uuid.UUID(int=7))]
                (root / "restart").touch()
                await asyncio.to_thread(subprocess.run, [binary, "--m6-organize", root, output], timeout=40, check=True)
                assert (root / "clear.passed").is_file()
                assert tomllib.loads((root / "recent.toml").read_text())["settings"]["ids"] == []
                events = (root / "events").read_text().splitlines()
                assert events.count("connection") == 2 and events.count("shell") == events.count("authenticated") == 1, events
            if args.suite == "m6":
                data = (root / "workspaces.toml").read_bytes()
                assert b"127.0.0.1" not in data and b"client_key" not in data
                assert (root / "secret").read_bytes() not in data
                assert b"moving.bin" not in data and b"pane-marker" not in data
                layout = tomllib.loads(data.decode())["settings"]
                assert layout["restore_on_start"] and "开发" in layout["named"]
                assert layout["named"]["开发"]["groups"][0]["title"] == "四个窗格"
                assert not (root / "remote" / "moving.bin").exists()
                events = (root / "events").read_text().splitlines()
                assert events.count("shell") == events.count("authenticated") == 5, events
                assert len(layout["named"]["双窗口"]["windows"]) == len(layout["last"]["windows"]) == 1
                # Simulate unplugging the display containing both saved windows.
                moved, count = re.subn(rb"bounds = \[[^\]]+\]", b"bounds = [-80000, -80000, 900, 600]", data)
                assert count == 5, count
                (root / "workspaces.toml").write_bytes(moved)
                await asyncio.to_thread(subprocess.run, [binary, "--m6-restore", root, output], timeout=40, check=True)
                assert (root / "restore.passed").is_file()
                after = tomllib.loads((root / "workspaces.toml").read_text(encoding="utf-8"))["settings"]
                assert "last" not in after and after["restore_on_start"]
                assert set(after["named"]) == {"开发", "双窗口"}
                assert (root / "events").read_text().splitlines().count("connection") == 5
            if args.suite == "m7":
                assert not (root / "events").exists()
            if args.suite == "m7-mfa":
                events = (root / "events").read_text().splitlines()
                assert events.count("mfa-team") == 2, events
                assert events.count("mfa-finish") == events.count("authenticated") == 1, events
                for log in [root / "events", *root.glob("*.toml")]:
                    for value in (b"demo-team", b"cancel-me", (root / "secret").read_bytes()):
                        assert value not in log.read_bytes()
            if args.suite == "m7-outage":
                events = (root / "events").read_text().splitlines()
                assert (root / "dropped-reply").exists()
                assert (root / "attempts").read_text().splitlines() == ["stalled"] * 3
                assert events.count("connection") == events.count("begin_auth") == 3, events
                assert events.count("shell") == events.count("authenticated") == 2, events
                assert "key-denied" in events and events.count("single-command") == 1, events
                assert "unexpected-input" not in events
            if args.suite == "m7-retry":
                events = (root / "events").read_text().splitlines()
                assert events.count("transient-reset") == 1, events
                assert events.count("shell") == 2, events
                assert events.count("connection") == 3, events
                assert events.count("single-command") == 1, events
            if args.suite == "m7-config":
                data = (root / "profiles.toml").read_bytes()
                assert len(tomllib.loads(data.decode())["profiles"]) == 3
                assert (root / "secret").read_bytes() not in data
                assert not (root / "events").exists()
                assert (root / "known_hosts").read_bytes() == known_hosts
            if args.suite == "m7-lock":
                assert not (root / "after-unlock.txt").exists()
                assert (root / "remote/before-lock.txt").read_bytes() == b"only after a fresh selection"
                events = (root / "events").read_text().splitlines()
                assert events.count("authenticated") == events.count("shell") == 1, events
                assert "unexpected-input" not in events
                for config in root.glob("*.toml"):
                    assert b"disposable-passphrase" not in config.read_bytes()
            if args.suite == "m10":
                first = (root / "events").read_text().splitlines()
                second = (root / "second" / "events").read_text().splitlines()
                assert first.count("exec") == 1 and second.count("exec") == 1, (first, second)
                assert first.count("shell") == second.count("shell") == 1
                assert second.count("authenticated") == 2
                assert second.count("monitor") >= 3
                assert not any("unexpected" in v for v in first + second)
                assert not tomllib.loads((root / "audit.toml").read_text())["settings"]["records"]
            if args.suite == "m9-events":
                events = (root / "events").read_text().splitlines()
                assert events.count("hook") == events.count("m9-event-lost") == 1, events
                assert events.count("m9-event-watch") == 2 and events.count("shell") == 3, events
            if args.suite == "m9-startup":
                events = (root / "events").read_text().splitlines()
                assert events.count("shell") == 2 and events.count("startup-ok") == 1, events
                assert (root / "secret").read_bytes() not in (root / "commands.toml").read_bytes()
            if args.suite == "m9":
                events = (root / "events").read_text().splitlines()
                assert len({e for e in events if e.startswith("all-received-")}) == 2, events
                assert events.count("m9-all") == 2 and events.count("m9-once") == 1, events
                assert events.count("m9-insert") == 1 and "m9-stale" not in events
                assert "unexpected-input" not in events
                logs = list((root / "Nexterm-logs").glob("*.log"))
                assert len(logs) == 1 and b"m9-once" in logs[0].read_bytes()
                assert b"m9-insert" not in logs[0].read_bytes()
                assert b"m9-all" not in logs[0].read_bytes()
                for candidate in logs + list(root.glob("*.toml")):
                    assert b"M9-FIXTURE-VALUE" not in candidate.read_bytes(), candidate.name
                assert b"m9-once" not in (root / "commands.toml").read_bytes()
                assert (root / "secret").read_bytes() not in logs[0].read_bytes()
            if args.suite == "m8-pool":
                events = (root / "events").read_text().splitlines()
                assert events.count("shell") == events.count("sftp") == events.count("authenticated") == 3, events
                for source in ("a.bin", "c.bin"):
                    assert (root / source).read_bytes() == (root / "remote" / source).read_bytes()
                assert not (root / "remote/b.bin").exists()
                assert not list(root.rglob("*.part")) and "unexpected-input" not in events
            if args.suite == "m8-resume":
                assert (root / "upload.bin").read_bytes() == (root / "remote" / "upload.bin").read_bytes()
                assert not list(root.rglob("*.part"))
            print("PASS", marker.read_text(encoding="utf-8"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("suite", choices=[
        "m5", "m6", "m7", "m7-mfa", "m7-retry", "m7-config", "m7-lock",
        "m8-resume", "m8-manage", "m9", "m9-startup",
        "m10",
        "m11-backup",
        "m11-link",
        "m11-recover",
        "m11-update",
        "m11-tray",
        "m11-language",
        "m6-organize",
        "m7-outage",
        "m8-pool",
        "m9-events",
        "m6-production",
    ])
    parser.add_argument("--release", action="store_true")
    options = parser.parse_args()
    subprocess.run([CARGO, "build", "--locked", "--features", "ui-smoke"] +
                   (["--release"] if options.release else []), cwd=PROJECT, check=True)
    with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
        runner.run(check(options))
