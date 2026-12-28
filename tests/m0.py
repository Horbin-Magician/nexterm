"""Loopback-only SSH/SFTP peer and native smoke-test launcher. No OS shell."""
import argparse
import asyncio
from contextlib import asynccontextmanager
from hashlib import sha256
import os
from pathlib import Path
import secrets
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib

import asyncssh

PROJECT = Path(__file__).resolve().parents[1]
CARGO = shutil.which("cargo") or str(
    Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "bin"
    / ("cargo.exe" if os.name == "nt" else "cargo")
)


def probe_compiler():
    """The compiler on a separate CI desktop may differ from the builder."""
    if filename := os.getenv("NEXTERM_PROBE_COMPILER_FILE"):
        return "builder " + (PROJECT / filename).read_text(encoding="utf-8").strip()
    try:
        return "runner " + subprocess.check_output(["rustc", "-V"], cwd=PROJECT, text=True).strip()
    except (OSError, subprocess.CalledProcessError):
        return "runner rustc unavailable"


def require_probe(target: Path):
    """Prebuilt test jobs must not run a normal desktop against user data."""
    app = target / "release" / ("nexterm.exe" if os.name == "nt" else "nexterm")
    version = tomllib.loads((PROJECT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    found = subprocess.check_output([app, "--version"], timeout=15, text=True).strip()
    if found != f"Nexterm {version} (ui-smoke)":
        raise ValueError("expected a matching release binary built with --features ui-smoke")


def smoke_output(target: Path, suite: str) -> Path:
    """Keep captures for separate runs without moving Cargo's binary or QEMU cache."""
    output = Path(os.getenv("NEXTERM_SMOKE_OUTPUT", target)).resolve() / suite
    output.mkdir(parents=True, exist_ok=True)
    return output


@asynccontextmanager
async def fixture(root: Path, deny_sftp=False, bench=False, write_delay=0.003, *,
                  bind="127.0.0.1", sparse_peer=None, sftp_bytes_per_sec=0):
    # AsyncSSH canonicalizes its chroot. macOS temp paths often start with
    # /var, a symlink to /private/var. Compare fault targets in the same
    # namespace so CLOSE actually performs the requested mutation.
    root = root.resolve(strict=True)
    remote = root / "remote"
    remote.mkdir()
    (remote / "docs").mkdir()
    (remote / "logs").mkdir()
    (remote / "欢迎.txt").write_text("Nexterm 你好 123\n", encoding="utf-8")
    (remote / "docs" / "readme.md").write_text("# Nexterm\n", encoding="utf-8")
    (root / "sample.bin").write_bytes(bytes(range(256)) * (65536 if bench else 8192))
    host_key = asyncssh.generate_private_key("ssh-ed25519")
    user_key = asyncssh.generate_private_key("ssh-ed25519")
    password = secrets.token_urlsafe(24)
    (root / "secret").write_text(password)
    (root / "fingerprint").write_text(host_key.get_fingerprint("sha256"))
    host_key.write_public_key(root / "server_key.pub")
    sftp_channel = None
    user_key.write_private_key(root / "client_key")
    user_key.write_private_key(root / "protected_key", passphrase=password, rounds=64)
    user_key.write_public_key(root / "client_key.pub")

    def record(event):
        with (root / "events").open("a", encoding="ascii") as log:
            print(event, file=log)

    class Server(asyncssh.SSHServer):
        def connection_made(self, conn):
            record("connection")
            if (root / "watch-network").is_file():
                def reset():
                    if conn.is_closed():
                        return
                    if (root / "reset-network").exists():
                        (root / "reset-network").unlink()
                        conn.abort()
                    else:
                        asyncio.get_running_loop().call_later(.05, reset)
                reset()
            if (root / "refuse-next").exists():
                (root / "refuse-next").unlink()
                record("transient-reset")
                conn.abort()

        def connection_requested(self, dest_host, dest_port, orig_host, orig_port):
            allowed = root / "allow-jump"
            if (allowed.is_file() and dest_host in ("127.0.0.1", "::1")
                    and allowed.read_text() == f"{dest_host} {dest_port}"):
                record("direct-tcpip")
                return True
            return False

        def server_requested(self, listen_host, listen_port):
            if (root / "allow-remote").is_file() and listen_host == "127.0.0.1":
                record("remote-tcpip")
                return True
            return False

        def connection_lost(self, exc):
            record("disconnected")

        def begin_auth(self, username):
            record("begin_auth")
            return True

        def public_key_auth_supported(self):
            return True

        def password_auth_supported(self):
            return True

        async def validate_password(self, username, candidate):
            if (root / "stall-password").exists():
                record("stalled-auth")
                await asyncio.sleep(45)
            return username == "demo" and candidate == password

        def validate_public_key(self, username, key):
            if (root / "reject-key").exists():
                record("key-denied")
                return False
            return username == "demo" and key == user_key.convert_to_public()

        def kbdint_auth_supported(self):
            return (root / "mfa").exists()

        def get_kbdint_challenge(self, username, lang, submethods):
            self.round = 0
            record("mfa-start")
            return ("Team", "Enter test team", "", [("Team name", True)])

        def validate_kbdint_response(self, username, responses):
            if self.round == 0 and responses == ["demo-team"]:
                self.round = 1
                record("mfa-team")
                return ("Verify", "Enter the current code", "", [("One time code", False)])
            record("mfa-finish")
            return self.round == 1 and responses == [password] and username == "demo"

        def auth_completed(self):
            record("authenticated")

    class Files(asyncssh.SFTPServer):
        def __init__(self, channel):
            nonlocal sftp_channel
            super().__init__(channel, chroot=str(remote))
            sftp_channel = channel
            self.read_pass = 0
            self.native_input = (root / "native-input").exists()
            self.sftp_due = 0.
            record("sftp")

        async def pace(self, size):
            # Share a budget across pipelined requests. Allow a small burst
            # instead of waking a coarse OS timer for every packet.
            now = asyncio.get_running_loop().time()
            self.sftp_due = max(now - .015, self.sftp_due) + size / sftp_bytes_per_sec
            if self.sftp_due - now >= .015:
                await asyncio.sleep(self.sftp_due - now)

        # Integration tests enable individual faults with marker files in
        # the parent of the SFTP root. A demo client cannot create them.
        def open(self, path, pflags, attrs):
            if self.native_input and not (pflags & asyncssh.FXF_WRITE):
                record("read-sample" if path.endswith("欢迎.txt".encode()) else "read-other")
            if (root / "read-only").exists() and pflags & asyncssh.FXF_WRITE:
                raise asyncssh.SFTPPermissionDenied("fixture is read-only")
            return super().open(path, pflags, attrs)

        def stage_attributes(self, result, name):
            # Model a server assigning a new file to a different group.
            if (name and Path(os.fsdecode(name)).match(".nexterm-*.part")
                    and (root / "stage-group").exists()):
                attrs = asyncssh.SFTPAttrs.from_local(result)
                attrs.uid = attrs.uid or 0
                attrs.gid = ((attrs.gid or 0) + 1) % 65536
                return attrs
            return result

        def fstat(self, file_obj):
            return self.stage_attributes(super().fstat(file_obj), getattr(file_obj, "name", None))

        def scandir(self, path):
            if self.native_input:
                record("scan-root" if path.strip(b"/") in (b"", b".") else "scan-folder")
            return super().scandir(path)

        def lstat(self, path):
            if self.native_input and path.strip(b"/").startswith(b"00-nexterm-"):
                record("check-target")
            return self.stage_attributes(super().lstat(path), path)

        async def realpath(self, path):
            if path == b"/logs" and (root / "slow-listing").exists():
                record("slow-listing")
                await asyncio.sleep(0.2)
            if path == b"/private" and (root / "deny-listing").exists():
                raise asyncssh.SFTPPermissionDenied("fixture directory denied")
            return super().realpath(path)

        async def read(self, file_obj, offset, size):
            if offset == 0:
                self.read_pass += 1
            if (self.read_pass >= 2 and offset >= 9 * 1024**2
                    and (root / "gate-download").exists()):
                # Hold the second (data) pass at 75% until the shell aborts.
                # Fast SFTP read-ahead otherwise finishes before the disconnect.
                for _ in range(400):
                    if not (root / "gate-download").exists():
                        break
                    await asyncio.sleep(.01)
            if offset >= 4 * 1024**2 and (root / "pause-once").exists():
                # Leave a deterministic cancellation window even when the
                # server accepts large, pipelined reads on a fast loopback.
                (root / "pause-once").unlink()
                await asyncio.sleep(2.5)
            if (root / "slow-read").exists():
                await asyncio.sleep(0.004)
            data = super().read(file_obj, offset, size)
            if sftp_bytes_per_sec:
                await self.pace(len(data))
            if sparse_peer is not None:
                sparse_peer.downloaded += len(data)
            return data

        async def write(self, file_obj, offset, data):
            if sftp_bytes_per_sec:
                await self.pace(len(data))
            if offset == 0 and (root / "stage-group").exists():
                record("draft-write")
            if sparse_peer is not None:
                return sparse_peer.write(file_obj, offset, data)
            # Make overlap with the terminal observable even on fast loopback.
            if bench or write_delay:
                await asyncio.sleep(0.017 if bench else write_delay)
            if (root / "gate-pool").exists() and offset >= 1024**2:
                kind = {b"A": "a", b"B": "b", b"C": "c"}[data[:1]]
                marker = root / f"gate-{kind}"
                if marker.exists():
                    (root / f"busy-{kind}").touch()
                    async with asyncio.timeout(40):
                        while marker.exists():
                            await asyncio.sleep(.015)
                if kind == "b":
                    raise asyncssh.SFTPFailure("No space left on device")
            if offset >= 65536 and (root / "disk-full").exists():
                raise asyncssh.SFTPFailure("No space left on device")
            return super().write(file_obj, offset, data)

        def remove(self, path):
            if (root / "deny-cleanup").exists():
                raise asyncssh.SFTPPermissionDenied("fixture cleanup denied")
            return super().remove(path)

        def close(self, file_obj):
            name = getattr(file_obj, "name", None)
            result = super().close(file_obj)
            if name and (root / "append-source").exists():
                path = Path(os.fsdecode(name))
                if path == remote / "mutable.log":
                    with path.open("ab") as log:
                        log.write(b"new line\n")
                    record("fault-appended-source")
            if name and (root / "replace-stage").exists():
                path = Path(os.fsdecode(name))
                if path.parent == remote and path.match(".nexterm-*.part"):
                    path.rename(remote / "moved-by-other")
                    path.write_bytes(b"another process")
                    record("fault-replaced-stage")
            return result

        def rename(self, oldpath, newpath):
            if (root / "drop-before-rename").exists():
                self.connection.abort()
                raise asyncssh.SFTPFailure("lost before commit")
            if (root / "competing-writer").exists() and newpath == b"/race.bin":
                # The target appeared after the last LSTAT, before RENAME.
                with (remote / "race.bin").open("xb") as output:
                    output.write(b"other writer")
            result = super().rename(oldpath, newpath)
            if (root / "hold-commit-ack").exists():
                async def wait_for_shutdown():
                    record("commit-published")
                    while (root / "hold-commit-ack").exists():
                        await asyncio.sleep(.05)
                    return result
                return wait_for_shutdown()
            if (root / "drop-after-rename").exists():
                self.connection.abort()
            return result

        def symlink(self, oldpath, newpath):
            raise asyncssh.SFTPPermissionDenied("links disabled")

        def link(self, oldpath, newpath):
            raise asyncssh.SFTPPermissionDenied("links disabled")

    async def separate(process):
        # Deterministic exec channels. Treat the SSH command as a fixture
        # selector only. Never pass its contents to a local shell or logger.
        behavior = root / "batch-behavior"
        mode = behavior.read_text() if behavior.is_file() else "ok"
        record("exec")
        if mode == "wait":
            await asyncio.sleep(6)
        elif mode == "hold":
            while (root / "batch-behavior").exists() and not process.is_closing():
                await asyncio.sleep(.025)
        elif mode == "disconnect":
            process.get_extra_info("connection").abort()
            return
        elif mode == "unknown":
            process.close()
            return
        elif mode == "flood":
            process.stdout.write("reply-contents" * 12000)
            process.stderr.write("error-contents" * 12000)
        if not process.is_closing():
            process.stdout.write("reply-contents\n")
            process.stderr.write("error-contents\n")
            process.exit(19 if mode == "error" else 0)

    async def shell(process):
        if (process.command and process.command.startswith("sh -s -- ") and
                "NEXTERM_LINUX" in process.command and not process.term_type):
            record("monitor")
            count = (root / "events").read_text().count("monitor")
            process.stdout.write(f"""NEXTERM/1
OS PRETTY_NAME="Alpine Linux (fixture)"
KERNEL 6.18.60-virt
BOOT b0e11dc5-78c9-48b7-b07c-64090c361171
CPU cpu {120+count*8} 3 10 {400+count*16} 5 1 2 3 0 0
UPTIME {90100+count} 3.5
LOAD 0.40 0.50 0.30 1/5 230
MEM MemTotal: 8388608 kB
MEM MemAvailable: 4718592 kB
MEM SwapFree: 1048576 kB
MEM SwapTotal: 1048576 kB
NET eth0: {80+count*32768} 0 0 0 0 0 0 0 {50+count*65536} 0 0 0 0 0 0 0
ROOT /dev/disk 83886080 33554432 50220000 40% /
PAGE 4096
""")
            if process.command.startswith("sh -s -- processes"):
                process.stdout.write(f"P 314 (demo) S 1 0 0 0 0 0 0 0 0 0 {12+count} 1 0 0 0 0 1 0 312 0 512\n")
            process.stdout.write("END\n")
            process.exit(0)
            return
        if process.command and process.command.startswith("python3 -I - "):
            record("unexpected-signal")
            process.exit(77)
            return
        if process.command == "fixture batch" and not process.term_type:
            await separate(process)
            return
        if process.command or process.subsystem or process.term_type != "xterm-256color":
            process.exit(1)
            return
        record("shell")
        if (root / "measure-first-pty").exists():
            cols, rows, _, _ = process.get_terminal_size()
            (root / "initial-pty").write_text(f"{cols}x{rows}", encoding="ascii")
        out = process.stdout
        marker = ""
        out.write("\033[1;36mNexterm\033[0m  你好 123\n")
        out.write("Local SSH test server  •  Type help for commands.\n\n")
        while True:
            out.write("\033[32mdemo@loopback\033[0m:\033[34m~\033[0m$ ")
            while True:
                try:
                    line = await process.stdin.readline()
                    break
                except asyncssh.TerminalSizeChanged:
                    if (root / "measure-first-pty").exists():
                        cols, rows, _, _ = process.get_terminal_size()
                        (root / "resized-pty").write_text(f"{cols}x{rows}", encoding="ascii")
                    record("resized")
            if (root / "quality").exists():
                allowed = {"q05-stream": "stream", "echo responsive": "responsive", "exit": "exit"}
                record("quality-" + allowed.get(line.strip(), "unexpected-input"))
            if not line or line.strip() == "exit":
                break
            command = line.strip()
            if command == "builtin cd -- '/work dir' && export NX_LANG='测试' && echo m9-start":
                record("startup-ok")
                out.write("launch confirmed\n")
            elif "__nx_after()" in command and (root / "signal-test").exists():
                marker = re.search("aid=([a-f0-9]{32})", command).group(1)
                record("hook")
                (remote / "日志 ' 01").mkdir(exist_ok=True)
                out.write(f"\033]7;file://nexterm-{marker}/logs\007")
                await asyncio.sleep(.045)
                out.write(f"\033]133;C;aid={marker}\007")
                await asyncio.sleep(.018)
                out.write(f"\033]7;file://nexterm-{marker}/日志 ' 01\007")
                out.write(f"\033]133;D;7;aid={marker}\007")
                out.write("\033]7;file://nexterm-wrong/docs\007")
            elif command in ("m9-event-watch", "m9-event-lost") and marker:
                record(command)
                out.write(f"\033]133;C;aid={marker}\007")
                out.write("\033]133;D;0;aid=another-pty\007")
                await asyncio.sleep(1.4)
                if command == "m9-event-lost":
                    process.get_extra_info("connection").abort()
                    return
                for _ in range(2):
                    out.write(f"\033]133;D;23;aid={marker}\007")
                    out.write(f"\033]7;file://nexterm-{marker}/logs\007")
                    await asyncio.sleep(.05)
            elif command.startswith("builtin cd -- ") and marker:
                record("correct-cd" if command == r"builtin cd -- '/日志 '\'' 01'" else "bad-cd")
            elif "unset -f __nx_after" in command and marker:
                record("unhook")
                out.write(f"\033]7;file://nexterm-{marker}/docs\007")
            elif command == "stty size":
                cols, rows, _, _ = process.get_terminal_size()
                out.write(f"size={rows}x{cols}\n")
            elif command == "whoami":
                out.write("demo\n")
            elif command == "pwd":
                out.write("/\n")
            elif command == "ls":
                out.write("  ".join(sorted(p.name for p in remote.iterdir())) + "\n")
            elif command == "m2-history":
                for i in range(180):
                    out.write(f"\033[36mrow-{i:03d}\033[0m  中文日志  |  session {i:03d}\n")
            elif command == "q05-stream" and (root / "quality").exists():
                loop = asyncio.get_running_loop()
                begin = loop.time()
                # 20 numbered lines every 10 ms without accumulating timer drift.
                for batch in range(6000):
                    await asyncio.sleep(max(0, begin + batch / 100 - loop.time()))
                    out.write("".join(f"q05-{i:06} {i:069}\n"
                                      for i in range(batch * 20, batch * 20 + 20)))
                    await out.drain()
                await asyncio.sleep(max(0, begin + 60 - loop.time()))
                (root / "stream-seconds").write_text(f"{loop.time() - begin:.5f}")
                out.write("q05-complete\n")
            elif command == "m5-sample":
                for n, level in enumerate(("Error", "ERROR", "error")):
                    out.write(f"{level}  {n:03d}  " + "中文测试" * 38 + "日志结尾\n")
                for n in range(50):
                    out.write(f"later-{n:03d}\n")
                cols, _, _, _ = process.get_terminal_size()
                out.write("https://example.org/test".ljust(cols) + "next\n2001:db8::1\n'/docs/demo file'\n/docs/readme.md\n")
            elif command == "m2-wrap":
                out.write("wrap-" + "0123456789" * 12 + "中文结尾\n")
            elif command == "m2-brief-editor":
                out.write("\033[?1049h\033[?2004h\033[Hbrief-editor")
                await asyncio.sleep(1)
                out.write("\033[?2004l\033[?1049l")
            elif command.startswith("echo "):
                if command.startswith("echo m9-"):
                    record(command[5:])
                    if command == "echo m9-all":
                        record(f"all-received-{id(process)}")
                elif command == "echo m1-only-once":
                    record("single-command")
                elif command == "echo 中文输入测试":
                    record("ime-once")
                elif command == "echo 粘贴内容":
                    record("paste-once")
                elif "never-submit" in command:
                    record("unexpected-input")
                out.write("reply=" + command[5:] + "\n")
            elif command == "help":
                out.write("help   whoami   pwd   ls   echo   stty size   exit\n")
            elif command == "drop-connection":
                process.get_extra_info("connection").abort()
                (root / "gate-download").unlink(missing_ok=True)
                return
            elif command == "close-sftp" and sftp_channel is not None:
                sftp_channel.close()
                await sftp_channel.wait_closed()
                out.write("files-closed\n")
            elif command:
                out.write("Test shell: use help\n")
        process.exit(0)

    listener = await asyncssh.create_server(
        # Q07 starts 25 local sessions per fixture simultaneously. The
        # default MaxStartups begins randomly dropping connections at 10.
        Server, bind, 0, server_host_keys=[host_key], process_factory=shell, max_startups=32,
        sftp_factory=None if deny_sftp else Files, allow_scp=False, encoding="utf-8",
    )
    async with listener:
        (root / "port").write_text(str(listener.get_port()))
        yield


async def gui(args):
    executable = "nexterm.exe" if os.name == "nt" else "nexterm"
    target = Path(os.getenv("CARGO_TARGET_DIR", PROJECT / "target")).resolve()
    binary = target / ("release" if args.release else "debug") / executable
    out = smoke_output(target, "m0")
    with tempfile.TemporaryDirectory(prefix="nexterm-") as temp:
        root = Path(temp).resolve()
        if not (args.demo or args.bench):
            (root / "measure-first-pty").touch()
        async with fixture(root, bench=args.bench):
            mode = "--demo" if args.demo else "--bench" if args.bench else "--smoke"
            process = await asyncio.create_subprocess_exec(str(binary), mode, str(root), str(out))
            try:
                code = await asyncio.wait_for(process.wait(), timeout=None if args.demo else 60)
            finally:
                if process.returncode is None:
                    process.kill()
                    await process.wait()
            if code:
                raise RuntimeError(f"GUI failed with code {code}")
            if args.demo:
                return
            if not (root / "passed").exists():
                raise RuntimeError("The GPUI smoke run did not complete")
            events = (root / "events").read_text().splitlines()
            for key in ("connection", "authenticated", "shell", "sftp"):
                if events.count(key) != 1:
                    raise AssertionError(events)
            copies = [root / "sample.bin", root / "remote" / "sample.bin"]
            if not args.bench:
                copies.append(root / "download.bin")
            hashes = [sha256(f.read_bytes()).hexdigest() for f in copies]
            if len(set(hashes)) != 1:
                raise AssertionError("Round-trip content mismatch")
            print("PASS: 1 SSH connection, 1 authentication, concurrent PTY + SFTP")
            print("SHA-256:", hashes[0])
            print((root / "passed").read_text())


async def serve(args):
    async with fixture(args.server, args.deny_sftp, bind="::1" if args.ipv6 else "127.0.0.1"):
        print("READY", flush=True)
        await asyncio.to_thread(sys.stdin.buffer.read, 1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--server", type=Path, help=argparse.SUPPRESS)
    mode.add_argument("--gui", action="store_true", help="native GPUI round-trip and frame capture")
    mode.add_argument("--bench", action="store_true", help="measure 100 echoes while idle and during upload")
    mode.add_argument("--demo", action="store_true", help="interactive loopback workspace")
    parser.add_argument("--release", action="store_true", help="use the optimized build for --gui, --bench or --demo")
    parser.add_argument("--deny-sftp", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--ipv6", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.server:
        # No subprocesses in the fixture. A selector also handles deliberate
        # TCP resets (e.g. a rejected host key) cleanly on Windows.
        with asyncio.Runner(loop_factory=asyncio.SelectorEventLoop) as runner:
            runner.run(serve(args))
    elif args.demo or args.gui or args.bench:
        subprocess.run([CARGO, "build", "--locked", "--features", "ui-smoke", *(["--release"] if args.release else [])], cwd=PROJECT, check=True)
        asyncio.run(gui(args))
    else:
        subprocess.run([CARGO, "test", "--locked", "-p", "nexterm-session", "--test", "loopback",
                        "--", "--ignored", "--nocapture"], cwd=PROJECT, check=True,
                       env=dict(os.environ, NEXTERM_TEST_PYTHON=sys.executable))


if __name__ == "__main__":
    main()
