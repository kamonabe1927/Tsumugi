"""Unconnected draft. Call once after existing recovery and selection.
Only ORIGINAL delegates the two reads. GREEN still requires all merge guards.
CANCELLED goes to the existing runner checks. Never retry an uncertain read.
"""
import json
import os
import re
import sqlite3
import stat
from pathlib import Path
import subprocess
from contextlib import closing
from dataclasses import dataclass

import one_round_ci as ci


@dataclass(frozen=True)
class _Slot:
    instant: int

    def scheduled_for_ms(self):
        return self.instant


def _read(*args):
    reply = subprocess.run(
        ["/Applications/Orca.app/Contents/Resources/bin/orca", "automations", *args, "--environment", "local", "--json"],
        env={"PATH": "/usr/bin:/bin"},
        check=True, timeout=10, stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    envelope = json.loads(reply.stdout)
    if envelope["ok"] is not True:
        raise ValueError
    return envelope["result"]


def _page(automation_id):
    data = _read("runs", "--id", automation_id, "--limit", "100")
    fields = ("runNumber", "trigger", "status", "createdAt", "scheduledFor",
              "startedAt", "launchedAt")
    if any(r["automationId"] != automation_id for r in data["runs"]):
        raise ValueError
    return {"runs": [{k: r.get(k) for k in fields} for r in data["runs"]],
            "nextCursor": data["nextCursor"]}


FINISHED = {"completed", "dispatch_failed", "failed", "cancelled", "skipped_precheck"}
PERIOD = 4 * 3600000


def verified_window(history, automation):
    """Non-body projections from runs (limit 100) and show, same fixed PM."""
    rows = history["runs"]
    if not isinstance(rows, list) or not 1 <= len(rows) <= 100:
        raise ValueError
    cursor = history["nextCursor"]
    numbers = [r["runNumber"] for r in rows]
    if any(type(n) is not int or n < 1 for n in numbers):
        raise ValueError
    if numbers != list(range(numbers[0], numbers[0] - len(rows), -1)):
        raise ValueError
    if cursor is None:
        if numbers[-1] != 1:
            raise ValueError
    elif len(rows) != 100 or numbers[-1] == 1 or not cursor:
        raise ValueError
    stamps = [r["createdAt"] for r in rows]
    if any(type(t) is not int for t in stamps) or stamps != sorted(stamps, reverse=True):
        raise ValueError
    scheduled = [r for r in rows if r["trigger"] == "scheduled"]
    if any(r["trigger"] not in ("scheduled", "manual") for r in rows):
        raise ValueError
    if any(type(r["scheduledFor"]) is not int for r in scheduled):
        raise ValueError
    latest = max(r["scheduledFor"] for r in scheduled)
    if (not ci.valid_slot(latest) or type(automation["nextRunAt"]) is not int
            or latest + PERIOD != automation["nextRunAt"]):
        raise ValueError
    return rows, scheduled, latest


SCHEMA = ("CREATE TABLE ci_claim(slot INTEGER NOT NULL, kind TEXT NOT NULL,"
          "PRIMARY KEY(slot,kind))")


@dataclass(frozen=True)
class Ledger:
    """Pin once at provisioning, never derive again on delivery.

    Private directory, dedicated to one target. The empty sibling directory
    survives SQLite-only rollback. Restoring both can defeat replay protection.
    """
    path: Path
    device: int
    inode: int

    def verify(self):
        path = self.path
        parent = path.parent.stat()
        info = path.lstat()
        if (path.name != "ledger" or path.resolve(strict=True) != path
                or parent.st_uid != os.getuid() or stat.S_IMODE(parent.st_mode) != 0o700
                or not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
                or info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) != 0o600
                or (info.st_dev, info.st_ino) != (self.device, self.inode)):
            raise ValueError

    def consume(self, target, kind, sha):
        self.verify()
        with closing(sqlite3.connect(self.path.as_uri() + "?mode=rw", uri=True)) as db:
            self.verify()
            if (db.execute("PRAGMA quick_check").fetchall() != [("ok",)]
                    or db.execute("SELECT sql FROM sqlite_master WHERE sql IS NOT NULL"
                                  ).fetchall() != [(SCHEMA,)]
                    or db.execute("SELECT 1 FROM ci_claim LIMIT 1").fetchone()):
                return ci.Decision.HOLD
            # Exclusive across roles, including after a database-only rollback.
            # Never remove on error or interrupt. Even a partial attempt is spent.
            self.path.with_name("spent").mkdir(mode=0o700)
            self.verify()
            return ci.check(_Slot(target), target, db, kind, sha)


def check(automation_id, target, ledger, kind, sha, reviewed):
    """Only a reviewed synchronous caller may pin the automation and target.

    Caller must stop on suspected restore or restart. A non-PM can also
    match. CLI failure, skipped/missing target or eviction beyond 100 rows
    can block normal rounds. Disconnect immediately after the target or skip.
    No CLI, local configuration, wall clock, or PR-supplied schedule.
    """
    try:
        if (not ci.valid_slot(target) or not isinstance(automation_id, str)
                or not automation_id.strip() or automation_id.startswith("-")
                or kind not in ("design", "impl") or not re.fullmatch("[0-9a-f]{40}", sha)
                or sha != reviewed):
            return ci.Decision.HOLD
        history = _page(automation_id)
        automation = _read("show", automation_id)["automation"]
        if (automation["id"] != automation_id or automation["enabled"] is not True
                or automation["agentId"] != "claude" or automation["timezone"] != "Asia/Tokyo"
                or automation["rrule"] != "23 0-20/4 * * *"):
            return ci.Decision.HOLD
        # Detect changes during show; two equal projections are not a snapshot.
        if history != _page(automation_id):
            return ci.Decision.HOLD
        rows, scheduled, latest = verified_window(history, automation)
        if latest < target:
            return ci.Decision.ORIGINAL
        matches = [r for r in scheduled if r["scheduledFor"] == target]
        if len(matches) != 1:
            # Cannot prove whether an absent target was skipped or omitted.
            return ci.Decision.HOLD
        row = matches[0]
        live = [r for r in rows if r["status"] not in FINISHED]
        if row["status"] in FINISHED:
            if latest > target or any(r["trigger"] == "manual" and
                                       r["status"] == "dispatched" and
                                       r["createdAt"] > row["createdAt"] for r in live):
                return ci.Decision.ORIGINAL
            return ci.Decision.HOLD
        if row["status"] != "dispatched":
            return ci.Decision.HOLD
        start, launch = row["startedAt"], row["launchedAt"]
        if (type(start) is not int or type(launch) is not int
                or not target <= start <= launch <= target + 720 * 60000):
            return ci.Decision.HOLD
        if latest > target:
            # A delayed PM may still be executing. Never assume it finished.
            if any(r["scheduledFor"] == latest and r["status"] == "dispatched"
                   and type(r.get("startedAt")) is int
                   and r["startedAt"] > start + 90 * 60000 for r in scheduled):
                return ci.Decision.ORIGINAL
            return ci.Decision.HOLD
        if len(live) != 1 or live[0] is not row:
            return ci.Decision.HOLD
        if type(ledger) is not Ledger:
            return ci.Decision.HOLD
        result = ledger.consume(target, kind, sha)
        # A racing second role must not fall through to another pair of reads.
        return ci.Decision.HOLD if result is ci.Decision.ORIGINAL else result
    except Exception:
        return ci.Decision.HOLD
