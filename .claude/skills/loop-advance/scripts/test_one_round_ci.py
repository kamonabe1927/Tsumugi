"""Offline tests for the candidate boundary. No PM launch or GitHub access."""
import sqlite3
import sys
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Barrier
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import one_round_ci as ci
from one_round_ci import Decision as D

TARGET = 1767279600000 // 14400000 * 14400000 + 3 * 3600000 + 23 * 60000
VERSION = "a" * 40


class Schedule:
    slot = TARGET

    def scheduled_for_ms(self):
        return self.slot


class TestCandidate(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name) / "ledger"
        self.db = sqlite3.connect(self.path)
        self.addCleanup(self.db.close)
        self.db.execute("CREATE TABLE ci_claim(slot INTEGER NOT NULL, kind TEXT NOT NULL,"
                        "PRIMARY KEY(slot,kind))")
        self.schedule = Schedule()
        self.job = dict(id=1, head_sha=VERSION, status="completed", conclusion="success")
        self.checks = dict(total_count=1, check_runs=[self.job])
        self.guard = dict(context="Frozen guard (status)", state="success")
        self.status = dict(sha=VERSION, total_count=1, state="success", statuses=[self.guard])
        fake = patch.object(ci.state, "gh", side_effect=[self.checks, self.status])
        self.read = fake.start()
        self.addCleanup(fake.stop)

    def check(self, kind="design", db=None):
        return ci.check(self.schedule, TARGET, db or self.db, kind, VERSION)

    def test_pair_and_restoration(self):
        self.assertEqual(self.check(), D.GREEN)
        self.assertEqual(self.check(), D.HOLD)
        self.assertEqual(self.check("impl"), D.ORIGINAL)
        self.assertEqual(self.check("impl"), D.HOLD)
        self.schedule.slot += 14400000
        for kind in ("impl", "design"):
            self.assertEqual(self.check(kind), D.ORIGINAL)
            self.assertEqual(self.check(kind), D.HOLD)
        self.schedule.slot = TARGET
        self.assertEqual(self.check(), D.HOLD)
        self.assertEqual(self.read.call_count, 2)
        for call, endpoint in zip(self.read.call_args_list, ("check-runs", "status")):
            self.assertTrue(call.args[0].endswith(f"/{VERSION}/{endpoint}?per_page=100"))
            self.assertEqual(call.kwargs, {"paginate": False})

    def test_parallel(self):
        barrier = Barrier(2)

        def attempt(_):
            db = sqlite3.connect(self.path)
            try:
                barrier.wait(timeout=5)
                return self.check("impl", db)
            finally:
                db.close()

        with ThreadPoolExecutor(2) as pool:
            self.assertCountEqual(pool.map(attempt, range(2)), [D.GREEN, D.HOLD])
        self.assertEqual(self.read.call_count, 2)

    def test_missing_slot_or_storage(self):
        for self.schedule.slot in (None, TARGET + 1, True):
            self.assertEqual(self.check(), D.HOLD)
        self.schedule.slot = TARGET
        self.db.execute("DROP TABLE ci_claim")
        self.assertEqual(self.check(), D.HOLD)
        self.read.assert_not_called()

    def test_unknown_receipt(self):
        self.read.side_effect = TimeoutError()
        self.assertEqual(self.check(), D.HOLD)
        self.assertEqual(self.check(), D.HOLD)
        self.read.assert_called_once()

    def test_interrupt_and_reopen(self):
        self.read.side_effect = [self.checks, KeyboardInterrupt()]
        with self.assertRaises(KeyboardInterrupt):
            self.check()
        self.db.close()
        db = sqlite3.connect(self.path)
        self.addCleanup(db.close)
        self.assertEqual(self.check(db=db), D.HOLD)
        self.assertEqual(self.read.call_count, 2)

    def test_runner_requires_existing_recovery(self):
        self.job["conclusion"] = "cancelled"
        self.assertEqual(self.check(), D.CANCELLED)
        self.assertEqual(self.check(), D.HOLD)
        self.assertEqual(self.read.call_count, 2)

    def test_failed(self):
        self.job["conclusion"] = "failure"
        self.assertEqual(self.check(), D.HOLD)

    def test_guard_missing(self):
        self.guard["context"] = "other"
        self.assertEqual(self.check(), D.HOLD)

    def test_incomplete(self):
        self.checks["total_count"] = 2
        self.assertEqual(self.check(), D.HOLD)

    def test_wrong_version(self):
        self.status["sha"] = "b" * 40
        self.assertEqual(self.check(), D.HOLD)

    def test_repeated_job(self):
        self.checks.update(total_count=2, check_runs=[self.job, self.job])
        self.assertEqual(self.check(), D.HOLD)
