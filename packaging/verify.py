"""Verify a matched Windows/macOS build before a GitHub Release is created."""
import json
import os
from pathlib import Path

from build import COMMIT, DIST, VERSION, metadata, sha


def verify(directory):
    expected = {}
    for label, ext, signature in [("windows-x64", "msi", "unsigned"), ("macos-arm64", "dmg", "ad-hoc")]:
        base = f"Nexterm-{VERSION}-{label}"
        path = directory / (base + ".json")
        info = json.loads(path.read_bytes())
        if (info["name"], info["version"], info["commit"], info["platform"], info["signature"],
            info["lockfile_sha256"]) != ("Nexterm", VERSION, COMMIT, label, signature, metadata()["lockfile_sha256"]):
            raise ValueError(f"mismatched metadata in {path}")
        expected[path.name] = sha(path)
        if set(info["files"]) != {base + ".zip", f"{base}.{ext}"}:
            raise ValueError(f"incomplete artifact list in {path}")
        for name, details in info["files"].items():
            artifact = directory / name
            if (artifact.is_symlink() or sha(artifact) != details["sha256"] or
                    artifact.stat().st_size != details["size"] or details["size"] == 0):
                raise ValueError(f"checksum/size mismatch: {name}")
            expected[name] = details["sha256"]
    if set(p.name for p in directory.iterdir()) - {"SHA256SUMS"} != set(expected):
        raise ValueError("unexpected files in release directory")
    checksums = "".join(f"{digest}  {name}\n" for name, digest in sorted(expected.items()))
    output = directory / "SHA256SUMS"
    if output.exists() and output.read_bytes() != checksums.encode():
        raise ValueError("mismatched SHA256SUMS")
    output.write_text(checksums, encoding="utf-8", newline="\n")
    print(checksums)


if __name__ == "__main__":
    if os.getenv("GITHUB_REF_TYPE") == "tag" and os.getenv("GITHUB_REF_NAME") != f"v{VERSION}":
        raise ValueError("unexpected release tag")
    verify(Path(os.getenv("NEXTERM_DIST", DIST)))
