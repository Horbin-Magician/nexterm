"""Stage, retry and verify releases against a local, in-memory GitHub fixture."""
import copy
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packaging"))
import publish


class Publishing(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.paths = {}
        for name in ("package.zip", "SHA256SUMS", "package.json"):
            path = Path(tmp.name) / name
            path.write_bytes(b"\x00\xab" + name.encode())
            self.paths[name] = path
        self.notes = Path(tmp.name) / "notes.md"
        self.notes.write_text("中文\n", encoding="utf-8")
        self.release = None
        self.tag = publish.COMMIT
        self.sent = []
        self.downloads = []
        self.patches = 0
        self.enterContext(patch.object(publish, "gh", self.gh))
        self.enterContext(patch.object(publish, "download", self.download))

    def upload(self, paths):
        for file in paths:
            if file.name in self.sent:
                self.fail("existing file uploaded twice")
            self.release["assets"].append({
                "id": len(self.sent) + 1, "name": file.name, "state": "uploaded",
                "size": file.stat().st_size, "digest": "sha256:" + publish.sha(file),
            })
            self.sent.append(file.name)

    def gh(self, *args):
        self.assertNotIn("--clobber", args)
        if args[0] == "api":
            if "/commits/" in args[1]:
                return json.dumps({"sha": self.tag})
            if "PATCH" in args:
                self.assertIn("draft=false", args)
                self.assertIn("make_latest=true", args)
                self.assertIn("name=Nexterm v0.1.0", args)
                self.assertEqual(set(self.downloads), set(self.paths))
                self.release.update(name="Nexterm v0.1.0", draft=False)
                self.patches += 1
                return json.dumps(self.release)
            return json.dumps([self.release] if self.release else [])
        if args[:2] == ("release", "create"):
            self.assertIn("--draft", args)
            self.assertIn("--verify-tag", args)
            self.assertIsNone(self.release)
            self.release = {"id": 3, "tag_name": args[2], "prerelease": False,
                            "name": args[args.index("--title") + 1], "draft": True,
                            "body": "中文\r\n", "assets": [], "html_url": "published"}
            self.upload(args[args.index("--notes-file") + 2:])
        elif args[:2] == ("release", "upload"):
            self.upload(args[5:])
        else:
            self.fail(args)

    def download(self, url, path):
        name = self.sent[int(url.rsplit("/", 1)[1]) - 1]
        self.downloads.append(name)
        path.write_bytes(self.paths[name].read_bytes())

    def run_job(self, run_id=9):
        return publish.publish("test/project", "v0.1.0", run_id, self.paths, self.notes)

    def start(self):
        self.gh("release", "create", "v0.1.0", "--draft", "--verify-tag",
                "--title", "Nexterm v0.1.0 (run 9)", "--notes-file", self.notes,
                self.paths["package.zip"])

    def test_create_and_retry_after_publish(self):
        self.assertEqual(self.run_job(), "published")
        self.downloads.clear()
        self.assertEqual(self.run_job(), "published")
        self.assertEqual(set(self.downloads), set(self.paths))
        self.assertEqual(self.patches, 1)

    def test_resume_partial_upload(self):
        self.start()
        self.assertEqual(self.run_job(), "published")
        self.assertEqual(len(self.sent), len(self.paths))

    def test_unrelated_drafts_and_bad_uploads_are_untouched(self):
        self.start()
        snapshot = copy.deepcopy(self.release)
        with self.assertRaises(ValueError):
            self.run_job(10)
        for change in [{"state": "starter"}, {"digest": None}, {"size": 0},
                       {"name": "extra"}, {"digest": "sha256:" + "0" * 64}]:
            self.release = copy.deepcopy(snapshot)
            self.release["assets"][0].update(change)
            with self.assertRaises(ValueError):
                self.run_job()
        self.release = copy.deepcopy(snapshot)
        self.release["assets"] *= 2
        with self.assertRaises(ValueError):
            self.run_job()
        self.assertEqual(self.sent, ["package.zip"])
        self.assertEqual(self.patches, 0)

    def test_corrupt_download_and_changes_before_publish(self):
        with patch.object(publish, "download", lambda _, path: path.write_bytes(b"bad")):
            with self.assertRaisesRegex(ValueError, "download mismatch"):
                self.run_job()
        for field in ["draft", "tag"]:
            def change(url, path):
                self.download(url, path)
                if field == "tag":
                    self.tag = "moved"
                else:
                    self.release["assets"][0]["id"] = 100

            with patch.object(publish, "download", change):
                with self.assertRaises(ValueError):
                    self.run_job()
            self.release["assets"][0]["id"] = 1
        self.assertEqual(self.patches, 0)


if __name__ == "__main__":
    unittest.main(buffer=True)
