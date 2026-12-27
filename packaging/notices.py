"""Build the target-specific third-party license file from the locked dependency graph."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
TARGETS = {"windows-x64": "x86_64-pc-windows-msvc", "macos-arm64": "aarch64-apple-darwin"}


def key(package):
    return f"{package['name']} {package['version']}"


def render(report, label):
    packages = sorted((c["package"] for c in report["crates"] if c["package"]["source"]), key=key)
    out = [f"Nexterm | Third-party notices | {label}", "",
           "This distribution includes the following Rust packages. Their licenses follow.",
           "The original source archives, including MPL-2.0 source, are available at",
           "the version-specific links below. The Nexterm repository includes Cargo.lock",
           "with the registry checksums. No third-party source files have been modified.", ""]
    notices = []
    for p in packages:
        if not p["source"].startswith("registry+"):
            raise ValueError(f"Check source distribution for {key(p)}")
        source = f"https://crates.io/api/v1/crates/{p['name']}/{p['version']}/download"
        out.append(f"{key(p)} | {p['license']} | {source}")
        for file in sorted(Path(p["manifest_path"]).parent.iterdir()):
            if (file.is_file() and file.stem.upper() in
                    {"NOTICE", "NOTICES", "COPYRIGHT", "THIRD_PARTY", "THIRD-PARTY", "THIRD-PARTY-NOTICES"}):
                notices.extend(["", f"{key(p)} | {file.name}", file.read_text(encoding="utf-8").strip()])
    out.extend(notices)
    covered = set()
    for license_info in report["licenses"]:
        used_by = sorted(set(key(c["crate"]) for c in license_info["used_by"] if c["crate"]["source"]))
        if not used_by:
            continue
        if not license_info["text"].strip():
            raise ValueError(f"Empty license for {used_by}")
        covered.update(used_by)
        out += ["", "=" * 72, license_info["name"], ", ".join(used_by), "", license_info["text"].strip()]
    missing = set(map(key, packages)) - covered
    if missing or not covered:
        raise ValueError(f"Missing license text for {missing}")
    print(f"{label}: included {len(covered)} third-party packages")
    return "\n".join(out) + "\n"


def generate(label, cargo_about, dest):
    with tempfile.TemporaryDirectory() as tmp:
        report = Path(tmp) / "report.json"
        subprocess.run([cargo_about, "generate", "--frozen", "--workspace", "--fail",
                        "--target", TARGETS[label], "--format", "json", "-o", report],
                       cwd=ROOT, check=True)
        content = render(json.loads(report.read_bytes()), label)
    dest.mkdir(parents=True, exist_ok=True)
    (dest / f"{label}.txt").write_text(content, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", choices=TARGETS)
    parser.add_argument("--cargo-about", default="cargo-about")
    parser.add_argument("--out", type=Path, default=ROOT / "target/notices")
    args = parser.parse_args()
    for target in [args.target] if args.target else TARGETS:
        generate(target, args.cargo_about, args.out)
