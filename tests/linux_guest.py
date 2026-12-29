"""Optional, disposable x86_64 Linux test machine for tests/m2.py.

The guest has no disks or shared directories. QEMU's restricted network
forwards a single loopback port to a key-only, non-root OpenSSH account.
No SSH config, credential, service or virtual machine is installed on the host.
"""
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import gzip
from hashlib import sha256
from pathlib import Path
import shutil
import socket
import stat
import subprocess
import tarfile
import time
import urllib.request

import asyncssh


ALPINE = "https://dl-cdn.alpinelinux.org/alpine/v3.23"
URLS = {
    "kernel": f"{ALPINE}/releases/x86_64/netboot/vmlinuz-virt",
    "initrd": f"{ALPINE}/releases/x86_64/netboot/initramfs-virt",
}


def assets(cache: Path, fetch: bool, python=False, fullscreen=False, shells=False):
    cache.mkdir(parents=True, exist_ok=True)
    hashes = Path(__file__).with_name("linux-assets.sha256").read_text().splitlines()

    if shells:
        hashes.extend(Path(__file__).with_name("linux-shells.sha256").read_text().splitlines())
    if fullscreen:
        hashes.extend(Path(__file__).with_name("linux-fullscreen.sha256").read_text().splitlines())
    if python:
        hashes.append("0f107d0a2179138115b2c41537f381f642c1181d1f004d9e90898adcfb475d57  python3-3.12.16-r0.apk")

    def verify(entry):
        digest, name = entry.split()
        path = cache / name
        if not path.exists() and fetch:
            url = URLS.get(name, f"{ALPINE}/main/x86_64/{name}")
            with urllib.request.urlopen(url, timeout=120) as response:
                payload = response.read(32 * 1024 * 1024)
            if sha256(payload).hexdigest() != digest:
                raise ValueError(f"Unexpected Alpine asset: {name}. Check the pinned release.")
            path.write_bytes(payload)
        if not path.is_file() or sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError(f"Missing or changed {path}. See CONTRIBUTING.md for Linux setup.")
        return path

    with ThreadPoolExecutor(4) as pool:
        return [p for p in pool.map(verify, hashes) if p.suffix == ".apk"]


INIT = b"""#!/bin/sh
export PATH=/usr/bin:/usr/sbin
/bin/busybox --install -s /usr/bin
set -ex
chmod 755 /
mount -t devtmpfs devtmpfs /dev
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mkdir -p /dev/pts /var/empty /run/sshd /tmp
mount -t tmpfs -o size=32m tmpfs /tmp
chmod 1777 /tmp
mount -t devpts devpts /dev/pts
hostname nexterm-lab
modprobe virtio-rng || true
modprobe virtio_net
ip link set lo up
ip link set eth0 up
ip addr add 10.0.2.15/24 dev eth0
chown -R 1000:1000 /home/demo
/usr/sbin/sshd -t -f /etc/sshd_config
exec /usr/sbin/sshd -D -e -f /etc/sshd_config
"""

CONFIG = b"""Port 22
HostKey /etc/guest_key
AuthorizedKeysFile /etc/authorized_keys
AllowUsers demo
PermitRootLogin no
PubkeyAuthentication yes
AuthenticationMethods publickey
PasswordAuthentication no
KbdInteractiveAuthentication no
DisableForwarding yes
UseDNS no
PrintLastLog no
PrintMotd no
Subsystem sftp internal-sftp
"""

PROFILE = b"""export LANG=C.UTF-8 LC_ALL=C.UTF-8
export PATH=/usr/bin:/usr/sbin
export PS1='demo@nexterm-lab:~$ '
export HISTFILE=/dev/null
export VIMINIT='set nocompatible number mouse=a ttymouse=sgr noswapfile viminfo='
"""


def overlay(packages, server, user):
    """Append a newc archive in RAM instead of unpacking Unix files onto Windows."""
    data = bytearray()
    directories = {"bin", "usr", "usr/bin", "usr/lib", "usr/sbin", "etc"}
    inode = 0

    def put(name, body=b"", mode=stat.S_IFREG | 0o644):
        nonlocal inode
        parent = name.rpartition("/")[0]
        if parent and parent not in directories:
            put(parent, mode=stat.S_IFDIR | 0o755)
            directories.add(parent)
        inode += 1
        encoded = name.encode() + b"\0"
        fields = (inode, mode, 0, 0, 1, 0, len(body), 0, 0, 0, 0, len(encoded), 0)
        data.extend(b"070701" + b"".join(f"{n:08x}".encode() for n in fields) + encoded)
        data.extend(bytes(-len(data) % 4))
        data.extend(body)
        data.extend(bytes(-len(data) % 4))

    for package in packages:
        with tarfile.open(package, "r:gz", ignore_zeros=True) as archive:
            for item in archive:
                if (not item.name.startswith(("usr/", "etc/terminfo/"))
                        and item.name not in ("bin/bash", "bin/zsh", "bin/zsh-5.9")):
                    continue
                if item.isfile() or item.islnk():
                    put(item.name, archive.extractfile(item).read(), stat.S_IFREG | (item.mode & 0o777))
                elif item.issym():
                    put(item.name, item.linkname.encode(), stat.S_IFLNK | 0o777)
    put("nexterm-init", INIT, stat.S_IFREG | 0o755)
    put("etc/passwd", b"root:x:0:0:root:/root:/bin/sh\nsshd:x:22:22:sshd:/var/empty:/bin/false\ndemo:x:1000:1000:demo:/home/demo:/bin/sh\n")
    put("etc/group", b"root:x:0:\nsshd:x:22:\ndemo:x:1000:\ntty:x:5:\n")
    put("etc/sshd_config", CONFIG)
    put("etc/guest_key", server.export_private_key("openssh"), stat.S_IFREG | 0o600)
    put("etc/authorized_keys", user.export_public_key("openssh"))
    put("etc/profile", PROFILE)
    put("etc/os-release", b'PRETTY_NAME="Alpine 3.23 (test guest)"\n')
    put("home/demo/notes.txt", "Nexterm\n".encode())
    text = "".join(f"row-{i:04d}  \u4e2d\u6587\u65e5\u5fd7  |  session {i:04d}\n" for i in range(1, 351))
    put("home/demo/history.log", text.encode())
    put("TRAILER!!!", mode=0)
    return gzip.compress(data, compresslevel=1)


@contextmanager
def guest(root: Path, cache: Path, qemu=None, fetch=False, *, python=False, fullscreen=False, shells=False):
    qemu = qemu or shutil.which("qemu-system-x86_64") or cache / "qemu/qemu-system-x86_64.exe"
    if not Path(qemu).is_file():
        raise RuntimeError("Specify --qemu with the path to qemu-system-x86_64")
    packages = assets(cache, fetch, python, fullscreen, shells)
    with socket.socket() as local:
        local.bind(("127.0.0.1", 0))
        port = local.getsockname()[1]
    server = asyncssh.generate_private_key("ssh-ed25519")
    user = asyncssh.generate_private_key("ssh-ed25519")
    user.write_private_key(root / "client_key")
    (root / "fingerprint").write_text(server.get_fingerprint("sha256"))
    (root / "port").write_text(str(port))
    image = root / "guest.cpio.gz"
    image.write_bytes((cache / "initrd").read_bytes() + overlay(packages, server, user))
    log = root / "console.log"
    command = [
        str(Path(qemu).resolve()), "-no-user-config", "-nodefaults", "-no-reboot",
        "-machine", "pc,accel=tcg", "-cpu", "max", "-m", "384M", "-display", "none",
        "-serial", "stdio", "-monitor", "none", "-device", "virtio-rng-pci",
        "-netdev", f"user,id=net0,restrict=on,hostfwd=tcp:127.0.0.1:{port}-:22",
        "-device", "virtio-net-pci,netdev=net0,romfile=",
        "-kernel", str((cache / "kernel").resolve()), "-initrd", str(image.resolve()),
        # This single-CPU, diskless TCG guest can miss the IO-APIC timer
        # self-test on Windows. Use its legacy interrupt controller instead.
        "-append", "console=ttyS0 quiet noapic rdinit=/nexterm-init panic=1",
    ]
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    with log.open("wb") as out:
        vm = subprocess.Popen(command, cwd=root, stdin=subprocess.DEVNULL,
                              stdout=out, stderr=subprocess.STDOUT, creationflags=flags)
        try:
            deadline = time.monotonic() + 90
            while b"Server listening on" not in log.read_bytes():
                if vm.poll() is not None or time.monotonic() > deadline:
                    # Keep the panic reason, not the register dump which follows.
                    head, panic, tail = log.read_bytes().partition(b"Kernel panic")
                    message = head + panic + tail.partition(b"\n")[0]
                    raise RuntimeError(message[-2000:].decode(errors="replace"))
                time.sleep(0.15)
            yield port
        finally:
            if vm.poll() is None:
                vm.terminate()
            try:
                vm.wait(timeout=5)
            except subprocess.TimeoutExpired:
                vm.kill()
                vm.wait()
