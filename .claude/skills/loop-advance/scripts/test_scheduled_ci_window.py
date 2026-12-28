"""Synthetic records only. No process, network, or deployed ledger."""
import json
import os
import sqlite3
import sys
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import scheduled_ci_window as window
from one_round_ci import Decision as D

P = window.PERIOD
TARGET = P * 1000 + 3 * 3600000 + 23 * 60000
VERSION = "a" * 40


def page(size=69, latest=TARGET, cursor=None):
    rows = []
    for i in range(size):
        slot = latest - i * P
        rows.append(dict(automationId="mock", runNumber=size-i+int(cursor is not None),
                         trigger="scheduled", scheduledFor=slot, createdAt=slot+1000,
                         startedAt=slot+60000, launchedAt=slot+61000,
                         status="completed" if i else "dispatched"))
    if size > 2:
        rows[-1].update(trigger="manual", scheduledFor=rows[-1]["scheduledFor"]+123)
        rows[-2]["status"] = "skipped_precheck"
    return dict(runs=rows, nextCursor=cursor)


class TestWindow(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name).resolve() / "ledger"
        with closing(sqlite3.connect(self.path)) as db:
            db.execute("CREATE TABLE ci_claim(slot INTEGER NOT NULL, kind TEXT NOT NULL,"
                       "PRIMARY KEY(slot,kind))")
        self.path.chmod(0o600)
        info = self.path.stat()
        self.ledger = window.Ledger(self.path, info.st_dev, info.st_ino)
        self.history = page()
        self.config = dict(id="mock", enabled=True, agentId="claude", timezone="Asia/Tokyo",
                           rrule="23 0-20/4 * * *", nextRunAt=TARGET+P)
        process = patch.object(window.subprocess, "run", side_effect=self.reply)
        self.process = process.start()
        self.addCleanup(process.stop)
        job = dict(id=1, head_sha=VERSION, status="completed", conclusion="success")
        guard = dict(context="Frozen guard (status)", state="success")
        pair = [dict(total_count=1, check_runs=[job]),
                dict(sha=VERSION, total_count=1, statuses=[guard], state="success")]
        get = patch.object(window.ci.state, "gh", side_effect=pair)
        self.get = get.start()
        self.addCleanup(get.stop)

    def reply(self, args, **kwargs):
        if args[2] == "show":
            data = dict(automation=self.config)
        else:
            data = self.history
        return SimpleNamespace(stdout=json.dumps(dict(ok=True, result=data)))

    def check(self, kind="design"):
        return window.check("mock", TARGET, self.ledger,
                            kind, VERSION, VERSION)

    def test_current_and_redelivery(self):
        self.assertEqual(self.check(), D.GREEN)
        self.assertEqual([c.args[0][2:] for c in self.process.call_args_list], [
            ["runs", "--id", "mock", "--limit", "100", "--environment", "local", "--json"],
            ["show", "mock", "--environment", "local", "--json"],
            ["runs", "--id", "mock", "--limit", "100", "--environment", "local", "--json"]])
        self.assertEqual(self.check(), D.HOLD)
        self.assertEqual(self.check("impl"), D.HOLD)
        self.assertEqual(self.get.call_count, 2)

    def test_two_roles_concurrently(self):
        with ThreadPoolExecutor(2) as pool:
            self.assertCountEqual(pool.map(self.check, ["design", "impl"]), [D.GREEN, D.HOLD])
        self.assertEqual(self.get.call_count, 2)

    def test_page_boundary(self):
        for count, cursor in [(0, None), (101, "next"), (99, "next"), (100, None), (100, "next")]:
            self.history = page(count, cursor=cursor)
            if count == 100:
                self.assertEqual(window.verified_window(self.history, self.config)[2], TARGET)
            else:
                self.assertEqual(self.check(), D.HOLD)
        self.assertEqual(self.check(), D.GREEN)

    def test_missing_target_after_claim(self):
        self.assertEqual(self.check(), D.GREEN)
        self.history["runs"].pop(0)
        self.assertEqual(self.check(), D.HOLD)
        self.history = page(1, TARGET+P)
        self.config["nextRunAt"] += P
        self.assertEqual(self.check(), D.HOLD)
        self.assertEqual(self.get.call_count, 2)

    def test_invalid_rows(self):
        for change in [dict(runNumber=66), dict(runNumber=True), dict(automationId="other"),
                       dict(scheduledFor=TARGET), dict(status="dispatched"),
                       dict(status="running", trigger="manual"), dict(createdAt=TARGET+P)]:
            self.history = page()
            self.history["runs"][1].update(change)
            self.assertEqual(self.check(), D.HOLD)
        self.get.assert_not_called()

    def test_unconfirmed_launch(self):
        for change in [dict(status="running"), dict(startedAt=None), dict(launchedAt=None),
                       dict(launchedAt=TARGET+1), dict(startedAt=TARGET+4*P)]:
            self.history = page()
            self.history["runs"][0].update(change)
            self.assertEqual(self.check(), D.HOLD)
        self.get.assert_not_called()

    def test_changed_during_show(self):
        def changed(args, **kwargs):
            if args[2] == "show":
                self.history["runs"][1]["status"] = "dispatch_failed"
            return self.reply(args, **kwargs)
        self.process.side_effect = changed
        self.assertEqual(self.check(), D.HOLD)
        self.get.assert_not_called()

    def test_target_outside_page(self):
        self.history = page(100, TARGET + 100 * P, "next")
        self.config["nextRunAt"] = TARGET + 101 * P
        self.assertEqual(self.check(), D.HOLD)
        self.get.assert_not_called()

    def test_change_after_last_read_is_invisible(self):
        # Model a writer committing immediately after the final projection.
        def late(args, **kwargs):
            reply = self.reply(args, **kwargs)
            if self.process.call_count == 3:
                self.history["runs"][0]["status"] = "completed"
            return reply
        self.process.side_effect = late
        self.assertEqual(self.check(), D.GREEN)
        self.assertEqual(self.check(), D.HOLD)
        self.assertEqual(self.get.call_count, 2)

    def test_failure_no_retry(self):
        self.process.side_effect = TimeoutError()
        self.assertEqual(self.check(), D.HOLD)
        self.process.assert_called_once()
        self.get.assert_not_called()

    def test_normal_and_overlap(self):
        with patch.object(window, "closing") as opened:
            for latest in (TARGET-P, TARGET+P):
                self.history = page(latest=latest)
                self.config["nextRunAt"] = latest + P
                self.assertEqual(self.check(), D.ORIGINAL)
            stale = self.history["runs"][1]
            stale.update(status="dispatched")
            self.assertEqual(self.check(), D.ORIGINAL)
            stale.update(startedAt=TARGET+3*3600000, launchedAt=TARGET+3*3600000)
            self.assertEqual(self.check(), D.HOLD)
            self.config["nextRunAt"] += P
            self.assertEqual(self.check(), D.HOLD)
            opened.assert_not_called()
        self.get.assert_not_called()

    def test_manual_after_target(self):
        self.history = page(latest=TARGET+P)
        self.history["runs"][0].update(trigger="manual", scheduledFor=TARGET+P+123)
        self.history["runs"][2]["status"] = "dispatched"
        self.assertEqual(self.check(), D.ORIGINAL)
        self.get.assert_not_called()

    def test_interrupt_closes_and_blocks_replay(self):
        self.get.side_effect = KeyboardInterrupt()
        db = sqlite3.connect(self.path)
        with patch.object(sqlite3, "connect", return_value=db), self.assertRaises(KeyboardInterrupt):
            self.check("impl")
        with self.assertRaises(sqlite3.ProgrammingError):
            db.execute("SELECT 1")
        self.assertEqual(self.check(), D.HOLD)
        self.get.assert_called_once()

    def test_history_guards(self):
        self.history["runs"].pop()
        self.assertEqual(self.check(), D.HOLD)
        self.history = page()
        self.history["runs"][-1]["trigger"] = "unknown"
        self.assertEqual(self.check(), D.HOLD)
        self.history = page(latest=TARGET-1)
        self.config["nextRunAt"] -= 1
        self.assertEqual(self.check(), D.HOLD)
        self.get.assert_not_called()

    def test_config(self):
        for key, value in dict(id="other", enabled=False, agentId="other",
                               timezone="UTC", rrule="other").items():
            with self.subTest(key=key), patch.dict(self.config, {key: value}):
                self.assertEqual(self.check(), D.HOLD)
                self.get.assert_not_called()

    def test_arguments(self):
        for change in [dict(automation_id="-x"), dict(automation_id=""),
                       dict(target=TARGET+1), dict(kind="other"),
                       dict(sha="bad", reviewed="bad"), dict(reviewed="b"*40)]:
            args = dict(automation_id="mock", target=TARGET, ledger=self.ledger,
                        kind="design", sha=VERSION, reviewed=VERSION)
            self.assertEqual(window.check(**(args | change)), D.HOLD)
            self.process.assert_not_called()
            self.get.assert_not_called()

    def test_envelope(self):
        def failed(args, **kwargs):
            value = json.loads(self.reply(args).stdout)
            value["ok"] = False
            return SimpleNamespace(stdout=json.dumps(value))
        self.process.side_effect = failed
        self.assertEqual(self.check(), D.HOLD)
        self.process.assert_called_once()
        self.get.assert_not_called()

    def test_local_environment(self):
        with patch.dict(os.environ, {"ORCA_ENVIRONMENT": "remote", "ORCA_PAIRING_CODE": "fake"}):
            self.assertEqual(self.check(), D.GREEN)
        for call in self.process.call_args_list:
            self.assertEqual(call.args[0][-3:], ["--environment", "local", "--json"])
            self.assertEqual(call.kwargs["env"], {"PATH": "/usr/bin:/bin"})

    def test_nonempty(self):
        with closing(sqlite3.connect(self.path)) as db:
            db.execute("INSERT INTO ci_claim VALUES (?, 'impl')", (TARGET-P,))
            db.commit()
        self.assertEqual(self.check(), D.HOLD)
        self.get.assert_not_called()

    def test_replacement(self):
        self.path.rename(self.path.with_name("old"))
        with closing(sqlite3.connect(self.path)) as db:
            db.execute(window.SCHEMA)
        self.path.chmod(0o600)
        self.assertEqual(self.check(), D.HOLD)
        self.path.unlink()
        self.assertEqual(self.check(), D.HOLD)
        self.assertFalse(self.path.exists())
        self.get.assert_not_called()

    def test_permissions_links_schema(self):
        self.path.chmod(0o644)
        self.assertEqual(self.check(), D.HOLD)
        self.path.chmod(0o600)
        link = self.path.with_name("link")
        os.link(self.path, link)
        self.assertEqual(self.check(), D.HOLD)
        link.unlink()
        with closing(sqlite3.connect(self.path)) as db:
            db.execute("CREATE TABLE extra(x)")
        self.assertEqual(self.check(), D.HOLD)
        self.get.assert_not_called()

    def test_database_only_restore(self):
        original = self.path.read_bytes()
        self.assertEqual(self.check(), D.GREEN)
        self.path.write_bytes(original)
        self.ledger.verify()
        self.assertEqual(self.check(), D.HOLD)
        self.assertEqual(self.get.call_count, 2)

    def test_ledger_rejection(self):
        pin = self.ledger
        for value in [None, lambda: None, window.Ledger(pin.path, pin.device+1, pin.inode)]:
            self.ledger = value
            self.assertEqual(self.check(), D.HOLD)
        self.ledger = pin
        with patch.object(os, "getuid", return_value=-1):
            self.assertEqual(self.check(), D.HOLD)
        self.path.write_bytes(b"invalid database")
        self.assertEqual(self.check(), D.HOLD)
        self.get.assert_not_called()
