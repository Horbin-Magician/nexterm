"""Publish only this tag workflow's verified files, even when a job is retried."""
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

from build import COMMIT, DIST, ROOT, VERSION, sha
from verify import verify


def gh(*args):
    return subprocess.check_output(["gh", *args], timeout=240)


def api(path, *args):
    return json.loads(gh("api", path, *args))


def inventory(release, paths):
    """Reject duplicate, unexpected, failed and stale uploads before making changes."""
    actual = {}
    for asset in release["assets"]:
        name = asset["name"]
        if name in actual or name not in paths:
            raise ValueError(f"unexpected release asset: {name!r}")
        file = paths[name]
        if (asset["state"] != "uploaded" or asset["size"] != file.stat().st_size
                or asset.get("digest") != "sha256:" + sha(file)):
            raise ValueError(f"release asset not ready or has a different digest: {name}")
        actual[name] = int(asset["id"])
    return actual


def download(url, path):
    with path.open("xb") as out:
        subprocess.run(["gh", "api", url, "-H", "Accept: application/octet-stream"],
                       stdout=out, timeout=120, check=True)


def publish(repo, tag, run_id, paths, notes):
    title = f"Nexterm {tag}"
    # A rerun of a failed upload retains its run ID. Never reuse another draft.
    staging = f"{title} (run {run_id})"
    endpoint = f"repos/{repo}/releases"
    body = notes.read_text(encoding="utf-8").strip()

    def find():
        releases = api(f"{endpoint}?per_page=100")
        matching = [item for item in releases if item["tag_name"] == tag]
        if not matching:
            return None
        release, = matching
        expected = staging if release["draft"] else title
        if (release["prerelease"] or release["name"] != expected
                or (release["body"] or "").replace("\r\n", "\n").strip() != body):
            raise ValueError("unrelated release or draft already uses this tag")
        return release

    def check_tag():
        if api(f"repos/{repo}/commits/{tag}")["sha"] != COMMIT:
            raise ValueError("remote tag does not point to the packaged commit")

    check_tag()
    release = find()
    if release is None:
        gh("release", "create", tag, "-R", repo, "--draft", "--verify-tag", "--title", staging,
           "--notes-file", notes, *paths.values())
        release = find()
    if not release:
        raise ValueError("draft not visible")
    release_id = int(release["id"])
    actual = inventory(release, paths)
    if release["draft"] and actual.keys() != paths.keys():
        # Never use --clobber. The read-back check also covers previously uploaded files.
        missing = sorted(paths.keys() - actual.keys())
        gh("release", "upload", tag, "-R", repo, *(paths[name] for name in missing))
        release = find()
        if not release or release["id"] != release_id or not release["draft"]:
            raise ValueError("draft changed during upload")
        actual = inventory(release, paths)
    if actual.keys() != paths.keys():
        raise ValueError("incomplete release")
    with tempfile.TemporaryDirectory() as tmp:
        for name, asset_id in actual.items():
            file = Path(tmp) / name
            download(f"{endpoint}/assets/{asset_id}", file)
            digest = sha(file)
            if digest != sha(paths[name]):
                raise ValueError(f"download mismatch: {name}")
            print(f"Verified {name} {digest}")
    check_tag()
    if release["draft"]:
        current = find()
        if (not current or current["id"] != release_id or not current["draft"]
                or inventory(current, paths) != actual):
            raise ValueError("draft changed during verification")
        release = api(f"{endpoint}/{release_id}", "-X", "PATCH", "-F", "draft=false",
                      "-f", "make_latest=true", "-f", f"name={title}")
    if (release["draft"] or release["prerelease"] or release["tag_name"] != tag
            or release["id"] != release_id or release["name"] != title):
        raise ValueError("unable to confirm publication")
    return release["html_url"]


if __name__ == "__main__":
    tag = f"v{VERSION}"
    if (not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag)
            or os.getenv("GITHUB_EVENT_NAME") != "push"
            or os.getenv("GITHUB_REF") != f"refs/tags/{tag}"
            or os.getenv("GITHUB_SHA") != COMMIT):
        raise ValueError("only the workflow for a matching version tag may publish")
    if not (DIST / "SHA256SUMS").is_file():
        raise ValueError("verified release is missing its checksum file")
    verify(DIST)
    print(publish(os.environ["GITHUB_REPOSITORY"], tag, int(os.environ["GITHUB_RUN_ID"]),
                  {p.name: p for p in sorted(DIST.iterdir())}, ROOT / f"docs/releases/{tag}.md"))
