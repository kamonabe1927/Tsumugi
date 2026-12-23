"""Offline tests. No commits, agents, credentials or network."""
import concurrent.futures
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import unittest

A, B = "a"*40, "b"*40


def url(pr, comment):
    return f"https://github.com/kamonabe1927/Tsumugi/pull/{pr}#issuecomment-{comment}"


class Observer(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.script = self.home / "observe.py"
        shutil.copyfile(Path(__file__).with_name("observe.py"), self.script)
        self.root = self.home / ".tsumugi-observe"
        self.db = self.root / "events-v2.db"

    def call(self, *args, ok=True):
        p = subprocess.run([sys.executable, "-IB", str(self.script), *args],
                           cwd=self.home, env={"HOME": str(self.home)}, capture_output=True)
        self.assertEqual(p.returncode == 0, ok)
        return p.stdout.decode().strip()

    def start(self, role="senior", pr="1", parent="-", key=None, base=A, head=B):
        key = key or self.call("id")
        return key, role, pr, self.call("begin", key, role, pr, parent, base, head)

    def end(self, run, comment="77", result="ok", base=A, head=B):
        self.call("end", *run, result, url(run[2], comment) if comment != "-" else "-", base, head)

    def summary(self):
        return json.loads(self.call("summary"))

    def reasons(self):
        return self.summary()["reasons"]

    def test_wrong_role_pr_cycle(self):
        for index, wrong in [(1, "gate"), (2, "2"), (3, "99")]:
            run = list(self.start())
            run[index] = wrong
            self.end(run)
        self.assertEqual(self.reasons()["conflict"], 3)
        self.assertEqual(self.reasons()["no_result"], 3)

    def test_cross_role_and_cross_pr_comment(self):
        self.end(self.start("gate"))
        self.end(self.start("verify"))
        self.assertEqual(self.reasons()["conflict"], 2)
        self.call("gemini", "1", url("1", "77"))
        self.call("gemini", "2", url("2", "77"))
        self.call("gemini", "2", url("2", "77"))
        self.assertEqual(self.reasons()["conflict"], 4)
        self.assertEqual(self.reasons()["external_only"], 2)
        self.assertEqual(self.summary()["recorded"], 4)

    def test_wrong_comment_origin(self):
        run = self.start()
        self.call("end", *run, "ok", url("2", "77"), A, B)
        self.assertEqual(self.reasons()["conflict"], 1)
        self.assertEqual(self.reasons()["no_result"], 1)
        self.call("gemini", "1", url("1", "77").replace("issuecomment", "discussion_r"), ok=False)
        self.assertNotIn(b"github.com", self.db.read_bytes())

    def test_same_role_other_cycle(self):
        first = self.start()
        self.end(first)
        self.end(self.start(parent=first[0]))
        self.assertEqual(self.reasons()["conflict"], 2)

    def test_replay_and_changed_result(self):
        first = self.start()
        self.assertEqual(first, self.start(key=first[0]))
        self.end(first)
        self.end(first)
        self.assertEqual(self.reasons(), {"no_pipe": 1, "no_model_receipt": 1})
        self.end(first, result="findings")
        self.assertEqual(self.reasons()["conflict"], 1)

    def test_stale_and_pending_parent(self):
        one = self.start()
        self.assertFalse(self.start(parent=one[0])[3])
        self.end(one)
        two = self.start(parent=one[0])
        self.assertTrue(two[3])
        self.end(two, "78")
        self.assertFalse(self.start(parent=one[0])[3])
        self.assertFalse(self.start("gate", parent=two[0])[3])
        self.assertFalse(self.start(pr="2", parent=two[0])[3])
        self.assertEqual(self.summary()["recorded"], 2)

    def test_parallel(self):
        with concurrent.futures.ThreadPoolExecutor(4) as pool:
            runs = list(pool.map(lambda _: self.start(), range(4)))
        self.assertEqual({r[3] for r in runs}, {"1", "2", "3", "4"})
        self.assertEqual(self.root.stat().st_mode & 0o777, 0o700)
        self.assertEqual(self.db.stat().st_mode & 0o777, 0o600)

    def test_morning_all_roles(self):
        self.assertEqual(self.summary()["coverage"], "unknown")
        self.end(self.start("gate", base="-", head="-"), base="-", head="-")
        self.end(self.start("verify"), "-", base=B)
        self.assertEqual(self.reasons(), {"no_version": 1, "version_mismatch": 1})

    def test_conflict_is_terminal(self):
        run = self.start()
        self.end(run)
        self.end((run[0], "gate", *run[2:]))
        self.assertEqual(self.start(key=run[0])[3], "")
        self.assertEqual(self.start(parent=run[0])[3], "")
        self.assertEqual(self.summary()["recorded"], 1)
        self.assertEqual(self.reasons()["conflict"], 1)

    def test_changed_begin_and_late_end(self):
        run = self.start()
        self.assertFalse(self.start(key=run[0], base=B)[3])
        self.end(run)
        self.assertFalse(self.start(key=run[0])[3])
        self.assertEqual(self.reasons()["no_result"], 1)

    def test_empty_parent_is_not_initial(self):
        for invalid in ("", " ", "unknown"):
            self.assertFalse(self.start(parent=invalid)[3])
        self.assertEqual(self.start(parent="-")[3], "1")
        self.assertEqual(self.summary()["recorded"], 1)

    def test_missing_link_is_not_missing_post(self):
        self.end(self.start(), "-")
        self.end(self.start("gate"), "-")
        self.end(self.start("gate", pr="-"), "-")
        self.start()
        counts = self.reasons()
        self.assertEqual(counts["no_comment"], 4)
        self.assertEqual(counts["no_comment.url_absent_or_unverified"], 2)
        self.assertEqual(counts["no_comment.pr_unknown"], 1)
        self.assertEqual(counts["no_comment.result_unavailable"], 1)
        with sqlite3.connect(self.db) as db:
            self.assertEqual(db.execute("select count(result_id) from runs").fetchone()[0], 0)

    def test_concurrent_replay_and_conflicting_end(self):
        key = self.call("id")
        with concurrent.futures.ThreadPoolExecutor(4) as pool:
            runs = list(pool.map(lambda _: self.start(key=key), range(4)))
            self.assertEqual({r[3] for r in runs}, {"1"})
            list(pool.map(lambda status: self.end(runs[0], result=status), ("ok", "findings")))
        self.assertFalse(self.start(key=key)[3])
        self.assertEqual(self.summary()["recorded"], 1)
        self.assertEqual(self.reasons()["conflict"], 1)

    def audit(self, count, runs, ok=True):
        data = "".join(f"{role} {pr} {cycle} {key}\n" for key, role, pr, cycle in runs)
        result = subprocess.run([sys.executable, "-IB", str(self.script), "audit", str(count)],
                                input=data, text=True, capture_output=True, cwd=self.home,
                                env={"HOME": str(self.home)})
        self.assertEqual(result.returncode == 0, ok)
        for row in runs:
            self.assertNotIn(row[0], result.stdout)
        report = json.loads(result.stdout)
        self.assertEqual(report["status"], "hold")
        self.assertEqual(report["coverage"], "unknown")
        self.assertEqual(report["unverified"], ["target_round", "independent_count"])
        return report

    def test_morning_then_consistency_gap(self):
        slots = [self.start("morning", str(i)) for i in range(1, 8)]
        for row in slots:
            self.end(row, "-", "returned")
        audit = self.audit(8, slots)
        self.assertEqual((audit["status"], audit["bound"], audit["reasons"]),
                         ("hold", 7, {"missing_slot": 1}))
        extra = self.start("other", "-", base="-", head="-")
        self.end(extra, "-", "returned", "-", "-")
        self.assertEqual(self.audit(8, slots + [extra])["declared"], "consistent")

    def test_advance_gap_and_empty_declaration(self):
        self.assertEqual(self.audit(4, [])["reasons"], {"missing_slot": 4})
        self.assertEqual(self.audit(0, [])["declared"], "empty")
        self.assertFalse(self.db.exists())
        runs = [self.start(r) for r in ("decision", "design", "senior", "gate")]
        for run in runs:
            self.end(run, "-")
        before = self.db.read_bytes()
        self.assertEqual(self.audit(4, runs)["declared"], "consistent")
        self.assertEqual(self.audit(4, runs[:-1] + runs[:1])["reasons"],
                         {"duplicate": 1, "missing_slot": 1})
        self.assertEqual(self.db.read_bytes(), before)

    def test_whole_slot_from_another_round(self):
        def batch():
            with concurrent.futures.ThreadPoolExecutor(4) as pool:
                rows = list(pool.map(self.start, ("decision", "design", "senior", "gate")))
            for row in rows:
                self.end(row, "-")
            return rows

        first, second = batch(), batch()
        # Even one complete old tuple looks valid. Neither result proves coverage.
        for slots in (second, second[:3] + first[3:]):
            report = self.audit(4, slots)
            self.assertEqual((report["declared"], report["bound"]), ("consistent", 4))
        wrong_id = (first[3][0], *second[3][1:])
        report = self.audit(4, second[:3] + [wrong_id])
        self.assertEqual(report["declared"], "inconsistent")
        self.assertEqual(report["reasons"], {"conflict": 1})

    def test_extra_slots_do_not_cap_bound(self):
        rows = [self.start(role) for role in ("decision", "design", "senior")]
        for row in rows:
            self.end(row, "-")
        report = self.audit(2, rows)
        self.assertEqual((report["expected"], report["bound"]), (2, 3))
        self.assertEqual(report["declared"], "inconsistent")
        self.assertEqual(report["reasons"], {"extra_slot": 1})
        repeated = self.audit(2, rows + rows[:1])
        self.assertEqual(repeated["bound"], 3)
        self.assertEqual(repeated["reasons"], {"extra_slot": 1, "duplicate": 1})

    def test_underreported_count_and_false_zero(self):
        rows = [self.start(role) for role in ("decision", "design", "senior", "gate")]
        for row in rows:
            self.end(row, "-")
        self.assertEqual(self.audit(3, rows[:3])["declared"], "consistent")
        self.assertEqual(self.audit(0, [])["declared"], "empty")
        self.assertEqual(self.audit(4, rows[:3])["declared"], "inconsistent")
        self.assertEqual(self.audit("", [], ok=False)["declared"], "unavailable")

    def test_audit_invalid_and_unfinished(self):
        a = self.start()
        b = self.start("gate")
        self.end(b, "-")
        unknown = ("0"*32, "gate", "1", "1")
        bad = (b[0], "other", "1", b[3])
        self.assertEqual(self.audit(3, [a, bad, unknown])["reasons"],
                         {"conflict": 1, "unfinished": 1, "missing_begin": 1})
        self.assertEqual(self.audit(1, [(a[0], "senior", "1", "?")])["reasons"],
                         {"invalid_slot": 1, "missing_slot": 1})

    def test_audit_numeric_validation_before_lookup_and_duplicate(self):
        valid = self.start()
        self.end(valid)
        pending = self.start("gate")
        absent = ("0"*32, "gate", "1", "1")
        for key in (valid[0], absent[0]):
            for pr, cycle in (("0", "1"), ("?", "1"), ("1", "-"), ("1", "01"),
                              ("1", "9"*19), ("9"*19, "1")):
                with self.subTest(registered=key == valid[0], pr=pr, cycle=cycle):
                    bad = (key, "senior", pr, cycle)
                    rows = [bad, valid, pending, absent, valid, bad]
                    report = self.audit(4, rows)
                    self.assertEqual((report["declared"], report["bound"]),
                                     ("inconsistent", 1))
                    self.assertEqual(report["reasons"], {
                        "invalid_slot": 2, "duplicate": 1, "missing_slot": 1,
                        "missing_begin": 1, "unfinished": 1})

    def test_invalid_numbers_do_not_require_storage(self):
        report = self.audit(1, [("1"*32, "senior", "-1", "1")])
        self.assertEqual(report["reasons"], {"invalid_slot": 1, "missing_slot": 1})
        self.assertFalse(self.root.exists())

    def test_audit_no_storage(self):
        self.root.touch()
        result = self.audit(1, [("1"*32, "senior", "1", "1")], ok=False)
        self.assertEqual(result["reason"], "audit_unavailable")

    def test_blocked_storage(self):
        self.root.touch()
        self.assertEqual(self.call("begin", "a"*32, "gate", "1", "-", A, B, ok=False), "")
        self.assertEqual(self.call("summary", ok=False), "")

    def test_withdraw_and_reenable(self):
        run = self.start()
        self.end(run)
        self.script.unlink()
        self.assertEqual(self.call("summary", ok=False), "")
        with sqlite3.connect(self.db) as db:
            self.assertEqual(db.execute("select count(*) from runs").fetchone()[0], 1)
        shutil.copyfile(Path(__file__).with_name("observe.py"), self.script)
        self.assertEqual(self.summary()["recorded"], 1)


if __name__ == "__main__":
    unittest.main()
