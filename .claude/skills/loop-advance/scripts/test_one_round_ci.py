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

    def test_parallel_roles_and_replays(self):
        for mode in ("delete", "wal"):
            with self.subTest(mode=mode):
                self.db.execute("DELETE FROM ci_claim")
                self.db.commit()
                self.assertEqual(self.db.execute(f"PRAGMA journal_mode={mode}").fetchone()[0], mode)
                barrier = Barrier(4)
                self.read.reset_mock()
                self.read.side_effect = [self.checks, self.status]

                def attempt(kind):
                    db = sqlite3.connect(self.path, timeout=5)
                    try:
                        db.execute("PRAGMA synchronous=FULL")
                        barrier.wait(timeout=5)
                        return self.check(kind, db)
                    finally:
                        db.close()

                with ThreadPoolExecutor(4) as pool:
                    results = list(pool.map(attempt, ["design", "impl"] * 2))
                self.assertCountEqual(results, [D.GREEN, D.ORIGINAL, D.HOLD, D.HOLD])
                self.assertEqual(self.read.call_count, 2)
                self.assertCountEqual(self.db.execute("SELECT kind FROM ci_claim").fetchall(),
                                      [("design",), ("impl",)])

    def test_writer_lock_precedes_claim_read(self):
        # A read under a deferred transaction can race a different role's claim.
        other = sqlite3.connect(self.path, timeout=0)
        self.addCleanup(other.close)
        locked = []

        def trace(sql):
            if sql.startswith("SELECT slot"):
                try:
                    other.execute("BEGIN IMMEDIATE")
                except sqlite3.OperationalError as exc:
                    locked.append("locked" in str(exc))
                else:
                    locked.append(False)
                    other.rollback()

        self.db.set_trace_callback(trace)
        self.assertEqual(self.check(), D.GREEN)
        self.assertEqual(locked, [True])

    def test_replay_rejected_before_primary_key_collision(self):
        self.assertIs(ci.reserve(self.db, TARGET, "impl"), True)
        # Exercise reserve directly: check() also converts constraint errors to HOLD.
        self.assertIs(ci.reserve(self.db, TARGET, "impl"), D.HOLD)
        self.assertFalse(self.db.in_transaction)

    def test_late_unclaimed_role(self):
        self.schedule.slot += 14400000
        self.assertEqual(self.check("design"), D.ORIGINAL)
        self.schedule.slot = TARGET
        self.assertEqual(self.check("impl"), D.HOLD)
        self.read.assert_not_called()

    def test_existing_transaction_untouched(self):
        self.db.execute("BEGIN")
        self.assertIs(ci.reserve(self.db, TARGET, "design"), D.HOLD)
        self.assertTrue(self.db.in_transaction)
        self.assertEqual(self.db.execute("SELECT * FROM ci_claim").fetchall(), [])

    def test_memory_file_guard(self):
        db = sqlite3.connect(":memory:")
        self.addCleanup(db.close)
        # Real memory databases also fail the journal guard. Isolate the path check.
        class MemoryWithAllowedJournal:
            in_transaction = False

            def execute(self, sql, *args):
                if sql == "PRAGMA journal_mode":
                    return db.execute("SELECT 'delete'")
                return db.execute(sql, *args)

        db.execute("CREATE TABLE ci_claim(slot, kind)")
        self.assertIs(ci.reserve(MemoryWithAllowedJournal(), TARGET, "design"), D.HOLD)
        self.assertEqual(self.check(db=db), D.HOLD)
        self.read.assert_not_called()

    def test_unsafe_storage(self):
        for pragma in ("journal_mode=memory", "journal_mode=off", "journal_mode=truncate",
                       "synchronous=NORMAL"):
            with self.subTest(pragma=pragma):
                self.db.execute("PRAGMA journal_mode=delete")
                self.db.execute("PRAGMA synchronous=FULL")
                self.db.execute("PRAGMA " + pragma)
                self.assertEqual(self.check(), D.HOLD)
                self.assertEqual(self.db.execute("SELECT * FROM ci_claim").fetchall(), [])
                self.read.assert_not_called()

    def test_invalid_inputs_do_not_claim(self):
        class IntSubclass(int):
            pass

        for bad in (True, False, None, TARGET + 60000, TARGET + 3600000,
                    TARGET + 1, IntSubclass(TARGET), float(TARGET), 0, -60000):
            with self.subTest(bad=bad):
                self.schedule.slot = bad
                self.assertEqual(self.check(), D.HOLD)
                self.schedule.slot = TARGET
                self.assertEqual(ci.check(self.schedule, bad, self.db, "design", VERSION), D.HOLD)
        for kind, version in [("other", VERSION), ("design", VERSION[:-1]),
                              ("impl", "z" * 40), ("impl", VERSION + "a")]:
            self.assertEqual(ci.check(self.schedule, TARGET, self.db, kind, version), D.HOLD)
        self.assertEqual(self.db.execute("SELECT * FROM ci_claim").fetchall(), [])
        self.read.assert_not_called()

    def assert_pair(self, checks, status, expected=D.HOLD):
        # Use an independent scheduled slot per fixture, never replay a previous claim.
        self.schedule.slot += 14400000
        self.read.reset_mock()
        self.read.side_effect = [checks, status]
        result = ci.check(self.schedule, self.schedule.slot, self.db, "design", VERSION)
        self.assertEqual(result, expected)
        self.assertEqual(self.read.call_count, 2)

    def test_job_guards(self):
        for fields in (dict(head_sha="b" * 40), dict(status="in_progress"),
                       dict(id=True), dict(id="1"), dict(id=0), dict(id=-1),
                       dict(conclusion="neutral"), dict(conclusion="skipped"),
                       dict(conclusion=None)):
            with self.subTest(fields=fields):
                self.assert_pair(dict(self.checks, check_runs=[dict(self.job, **fields)]),
                                 self.status)
        for conclusion, expected in [("success", D.GREEN), ("cancelled", D.CANCELLED),
                                     ("failure", D.HOLD), ("skipped", D.HOLD)]:
            jobs = [self.job, dict(self.job, id=2, conclusion=conclusion)]
            self.assert_pair(dict(total_count=2, check_runs=jobs), self.status, expected)

    def test_context_guards(self):
        for state in ("pending", "failure"):
            self.assert_pair(self.checks, dict(self.status, state=state))
            self.assert_pair(self.checks, dict(self.status, total_count=2, statuses=[
                self.guard, dict(context="other", state=state)]))
        for name in (None, 1, "", self.guard["context"]):
            self.assert_pair(self.checks, dict(self.status, total_count=2, statuses=[
                self.guard, dict(self.guard, context=name)]))

    def test_page_limits(self):
        for count in (0, 1, 99, 100, 101):
            expected = D.GREEN if 0 < count < 100 else D.HOLD
            jobs = [dict(self.job, id=i+1) for i in range(count)]
            contexts = [self.guard] + [dict(self.guard, context=str(i)) for i in range(1, count)]
            with self.subTest(count=count):
                self.assert_pair(dict(total_count=count, check_runs=jobs), self.status, expected)
                self.assert_pair(self.checks, dict(self.status, total_count=count,
                                                  statuses=contexts[:count]), expected)
        for count in (True, 1.0, 2):
            self.assert_pair(dict(self.checks, total_count=count), self.status)
            self.assert_pair(self.checks, dict(self.status, total_count=count))

    def test_lost_commit_acknowledgement(self):
        class LostAck(sqlite3.Connection):
            def execute(self, sql, *args):
                cursor = super().execute(sql, *args)
                if sql == "COMMIT":
                    raise sqlite3.OperationalError("lost acknowledgement")
                return cursor

        db = sqlite3.connect(self.path, factory=LostAck)
        self.addCleanup(db.close)
        self.assertEqual(self.check(db=db), D.HOLD)
        self.assertEqual(self.check(), D.HOLD)
        self.assertEqual(self.check("impl"), D.ORIGINAL)
        self.read.assert_not_called()

    def test_empty_page_rejected_before_decision(self):
        # Empty arrays can also be rejected by later checks, masking this guard.
        for key in ("check_runs", "statuses"):
            with self.assertRaises(ValueError):
                ci.complete({key: [], "total_count": 0}, key)

    def test_lock_timeout_before_claim(self):
        other = sqlite3.connect(self.path, timeout=0)
        self.addCleanup(other.close)
        self.db.execute("BEGIN IMMEDIATE")
        self.assertEqual(self.check(db=other), D.HOLD)
        self.read.assert_not_called()
        self.db.rollback()
        self.assertEqual(self.check(db=other), D.GREEN)
        self.assertEqual(self.read.call_count, 2)

    def test_cancelled_with_other_failures(self):
        for result in ("failure", "timed_out", "neutral", "skipped"):
            jobs = [dict(self.job, conclusion="cancelled"),
                    dict(self.job, id=2, conclusion=result)]
            self.assert_pair(dict(total_count=2, check_runs=jobs), self.status)

    def test_second_response_lost(self):
        self.read.side_effect = [self.checks, TimeoutError()]
        self.assertEqual(self.check(), D.HOLD)
        self.assertEqual(self.check(), D.HOLD)
        self.assertEqual(self.check("impl"), D.ORIGINAL)
        self.assertEqual(self.read.call_count, 2)

    def faulting_connection(self, error, *, committed, fail_cleanup=False):
        class Fault(sqlite3.Connection):
            rollbacks = 0

            def execute(self, sql, *args):
                if sql == "COMMIT":
                    if committed:
                        super().execute(sql, *args)
                    raise error
                if sql == "ROLLBACK":
                    self.rollbacks += 1
                    if fail_cleanup:
                        raise sqlite3.OperationalError("cleanup failed")
                return super().execute(sql, *args)

        db = sqlite3.connect(self.path, factory=Fault, timeout=0)
        self.addCleanup(db.close)
        return db

    def test_interrupt_after_commit_survives_and_prevents_replay(self):
        for kind, error in (("design", KeyboardInterrupt()), ("impl", SystemExit(7))):
            with self.subTest(kind=kind):
                db = self.faulting_connection(error, committed=True)
                with self.assertRaises(type(error)) as raised:
                    self.check(kind, db)
                self.assertIs(raised.exception, error)
                self.assertEqual(db.rollbacks, 0)
                self.assertFalse(db.in_transaction)
                self.assertEqual(self.db.execute(
                    "SELECT count(*) FROM ci_claim WHERE slot=? AND kind=?", (TARGET, kind)
                ).fetchone(), (1,))
                self.assertEqual(self.check(kind), D.HOLD)
                self.read.assert_not_called()

    def test_interrupt_before_commit_rolls_back(self):
        for error in (KeyboardInterrupt(), SystemExit(7)):
            with self.subTest(error=type(error)):
                db = self.faulting_connection(error, committed=False)
                with self.assertRaises(type(error)) as raised:
                    self.check(db=db)
                self.assertIs(raised.exception, error)
                self.assertEqual(db.rollbacks, 1)
                self.assertFalse(db.in_transaction)
                self.assertEqual(self.db.execute("SELECT * FROM ci_claim").fetchall(), [])
                self.read.assert_not_called()

    def test_cleanup_error_preserves_original(self):
        for error in (KeyboardInterrupt(), SystemExit(7), sqlite3.OperationalError("original")):
            with self.subTest(error=type(error)):
                db = self.faulting_connection(error, committed=False, fail_cleanup=True)
                with self.assertRaises(type(error)) as raised:
                    ci.reserve(db, TARGET, "design")
                self.assertIs(raised.exception, error)
                self.assertEqual(db.rollbacks, 1)
                self.assertTrue(db.in_transaction)
                self.assertEqual(self.check(db=db), D.HOLD)
                db.close()
                self.assertEqual(self.db.execute("SELECT * FROM ci_claim").fetchall(), [])
                self.read.assert_not_called()

    def test_commit_error_identity_and_hold(self):
        error = sqlite3.OperationalError("lost commit reply")
        db = self.faulting_connection(error, committed=True)
        with self.assertRaises(sqlite3.OperationalError) as raised:
            ci.reserve(db, TARGET, "design")
        self.assertIs(raised.exception, error)
        self.assertEqual(self.check(), D.HOLD)
        before = self.faulting_connection(error, committed=False)
        self.assertEqual(self.check("impl", before), D.HOLD)
        self.assertEqual(before.rollbacks, 1)
        self.assertEqual(self.db.execute("SELECT kind FROM ci_claim").fetchall(), [("design",)])
        self.read.assert_not_called()
