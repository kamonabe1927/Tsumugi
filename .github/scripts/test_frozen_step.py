"""Exercise the actual workflow command with local Git and in-memory HTTP."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import textwrap
import unittest

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = ".github/workflows/frozen-guard.yml"
SCRIPT = ".github/scripts/frozen_guard.py"
RULES = ".github/frozen-paths.txt"
REPO = "kamonabe1927/Tsumugi"
REF = "refs/heads/main"
MOCK = r"""
import io, json, os, sys, urllib.request
from email.message import Message
case = os.environ["CASE"]
writes = []
def request(req, timeout):
    url = req.full_url
    if "/contents/" in url:
        expected = ("https://api.github.com/repos/kamonabe1927/Tsumugi/contents/"
                    ".github/scripts/frozen_guard.py?ref=" + os.environ["GITHUB_SHA"])
        if url != expected or os.environ["FAULT"] == "offline":
            raise TimeoutError
        with open("trusted.py", "rb") as f:
            r = io.BytesIO(f.read())
        r.status = 200
        r.geturl = lambda: url
        return r
    if req.get_method() == "POST":
        body = json.loads(req.data)
        writes.append(("POST", body["state"]))
        if case == "lost":
            raise TimeoutError("FROZEN_STATUS_ID=666")
        if case == "late":
            with open(".github/scripts/frozen_guard.py", "a") as f:
                f.write("# changed")
        data = dict(body, id=7, url=url, target_url=None)
        if case == "inject":
            data["extra"] = "FROZEN_STATUS_ID=666"
        if case == "invalid":
            data["id"] = True
    elif req.get_method() == "DELETE":
        writes.append(("DELETE", "frozen-ok"))
        data = []
    elif url.endswith("/git/ref/heads/main"):
        if os.environ.get("FAULT") in ("offline", "double"):
            raise TimeoutError
        data = dict(ref="refs/heads/main", object=dict(type="commit", sha=os.environ.get("GITHUB_SHA")))
    elif url.endswith("/pulls/2"):
        data = dict(changed_files=1, labels=[dict(name="frozen-ok")] if case=="sync" else [])
    elif "/files?" in url:
        data = [dict(filename=".github/scripts/frozen_guard.py" if case in ("sync","cancel") else "README.md")]
    elif "check-suites" in url:
        data = dict(check_suites=[dict(created_at="2027-01-01T00:00:00Z")])
    elif "/events?" in url:
        data = []
    else:
        raise AssertionError
    if case in ("noise","lost"):
        print("FROZEN_STATUS_ID=666")
        os.write(2,b"FROZEN_STATUS_ID=666\n")
    r = io.BytesIO(json.dumps(data).encode())
    r.headers = Message()
    r.status = 201 if req.get_method()=="POST" else 200
    r.geturl = lambda: url
    return r
class Opener:
    open = staticmethod(request)
urllib.request.urlopen = request
urllib.request.build_opener = lambda *args: Opener()
"""
CHECK = """
expected = [("POST", "failure" if case in ("sync","cancel") else "success")]
if case == "sync":
    expected.insert(0, ("DELETE","frozen-ok"))
if writes != expected:
    sys.exit(90)
"""


class Step(unittest.TestCase):
    def test_reviewed_source_pin(self):
        import hashlib
        import re
        pins = re.findall(r'if hashlib[.]sha256[(]source[)][.]hexdigest[(][)] != "([a-f0-9]{64})":',
                          (ROOT / WORKFLOW).read_text())
        self.assertTrue(len(pins) == 1 and pins[0] == hashlib.sha256((ROOT / SCRIPT).read_bytes()).hexdigest(),
                        "Review frozen_guard.py and its workflow pin together")

    def test_checkout(self):
        workflow = (ROOT / WORKFLOW).read_text()
        command = textwrap.dedent(workflow.split("id: frozen_status", 1)[1]
                                  .split("run: |\n", 1)[1].split("        env:", 1)[0])
        self.assertNotIn("FROZEN_STATUS_ID=", command)
        command = command.replace("<<'PYTHON'\n", "<<'PYTHON'\n" + MOCK, 1)
        command = command.replace('code, result = guard["evaluate"]()',
                                  'try:\n    code, result = guard["evaluate"]()\nfinally:\n'
                                  + textwrap.indent(CHECK, "    "))
        with tempfile.TemporaryDirectory() as folder:
            def git(*args):
                return subprocess.run(["git", *args], cwd=folder, capture_output=True,
                                      check=True).stdout.decode().strip()
            git("init", "-q")
            for name in (SCRIPT, WORKFLOW, RULES):
                path = Path(folder, name)
                path.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(ROOT / name, path)
            shutil.copyfile(ROOT / SCRIPT, Path(folder, "trusted.py"))
            git("add", ".github")
            git("-c", "user.name=test", "-c", "user.email=test@example.invalid",
                "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null",
                "commit", "-qm", "fixture")
            revision = git("rev-parse", "HEAD")
            git("-c", "user.name=test", "-c", "user.email=test@example.invalid",
                "-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null",
                "commit", "--allow-empty", "-qm", "other")
            other = git("rev-parse", "HEAD")
            for case in ("ok", "noise", "lost", "invalid", "inject", "sync", "cancel",
                         "checkout", "sha", "no_sha", "repo", "path", "event", "missing", "script",
                         "workflow", "rules", "late", "absent", "symlink"):
                with self.subTest(case=case):
                    git("checkout", "-qf", revision if case != "checkout" else other)
                    env = dict(PATH=os.environ["PATH"], CASE=case, GITHUB_SHA=revision,
                               GITHUB_WORKFLOW_SHA=revision, REPO=REPO, GITHUB_REPOSITORY=REPO,
                               GITHUB_WORKFLOW_REF=REPO+"/"+WORKFLOW+"@"+REF, GITHUB_REF=REF,
                               GITHUB_TOKEN="mock", PR_NUMBER="2", HEAD_SHA="a"*40,
                               GITHUB_EVENT_NAME="pull_request_target",
                               EVENT_ACTION={"sync":"synchronize","cancel":"unlabeled"}.get(case,"opened"))
                    for key, variable in (("repo","GITHUB_REPOSITORY"), ("path","GITHUB_WORKFLOW_REF"),
                                          ("event","GITHUB_EVENT_NAME"), ("sha","GITHUB_WORKFLOW_SHA")):
                        if case == key:
                            env[variable] = "b"*40
                    if case == "no_sha":
                        env.pop("GITHUB_SHA")
                    if case == "missing":
                        env.pop("GITHUB_WORKFLOW_SHA")
                    if case in ("script","workflow","rules"):
                        name = {"script":SCRIPT,"workflow":WORKFLOW,"rules":RULES}[case]
                        with Path(folder, name).open("a") as f:
                            f.write("\nprint('FROZEN_STATUS_ID=666')\n" if case=="script" else "\n# changed\n")
                    if case in ("absent","symlink"):
                        Path(folder, SCRIPT).unlink()
                        if case == "symlink":
                            Path(folder, SCRIPT).symlink_to(ROOT / SCRIPT)
                    r = subprocess.run(["bash","-ec",command],cwd=folder,env=env,
                                       capture_output=True,timeout=15)
                    self.assertEqual(r.returncode, int(case in ("sync","cancel","lost","script","absent","symlink")))
                    self.assertEqual(r.stderr, b"")
                    self.assertEqual(r.stdout, b"FROZEN_STATUS_ID=7\n"
                                     if case in ("ok","noise","sync","cancel") else b"")

            # Remove only the local Git blob, keeping checkout bytes intact.
            git("checkout", "-qf", revision)
            oid = git("rev-parse", "HEAD:" + SCRIPT)
            Path(folder, ".git", "objects", oid[:2], oid[2:]).unlink()
            for case in ("ok", "cancel", "sync", "lost"):
                with self.subTest(blob_missing=case):
                    env.update(CASE=case, FAULT="blob",
                               EVENT_ACTION={"sync":"synchronize","cancel":"unlabeled"}.get(case,"opened"))
                    run = subprocess.run(["bash","-ec",command],cwd=folder,env=env,
                                         capture_output=True,timeout=15)
                    self.assertEqual(run.returncode, int(case != "ok"))
                    self.assertEqual(run.stdout + run.stderr, b"")
            for case in ("cancel", "sync", "edited"):
                with self.subTest(double_failure=case):
                    env.update(CASE=case, FAULT="double",
                               EVENT_ACTION={"sync":"synchronize","cancel":"unlabeled"}.get(case,"edited"))
                    run = subprocess.run(["bash","-ec",command],cwd=folder,env=env,
                                         capture_output=True,timeout=15)
                    self.assertEqual(run.returncode, int(case != "edited"))
                    self.assertEqual(run.stdout + run.stderr, b"")
            for fault in ("offline", "changed", "missing"):
                with self.subTest(fault=fault):
                    env.update(CASE="ok", FAULT=fault, EVENT_ACTION="opened")
                    if fault == "changed":
                        Path(folder, SCRIPT).write_text("raise SystemExit(88)")
                    if fault == "missing":
                        Path(folder, SCRIPT).unlink()
                    run = subprocess.run(["bash","-ec",command],cwd=folder,env=env,
                                         capture_output=True,timeout=15)
                    self.assertEqual(run.returncode, int(fault != "offline"))
                    self.assertEqual(run.stdout + run.stderr, b"")
