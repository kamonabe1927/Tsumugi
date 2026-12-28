"""Draft only: no CLI, scheduling, approval, or change to the running PM.

After cancellation recovery and candidate selection, the PM would call check()
instead of the two reads. Only ORIGINAL delegates those reads to the PM.
GREEN only satisfies the CI prerequisite. All other merge checks still apply.
"""
import re
import sqlite3
from datetime import datetime, timezone
from enum import Enum, auto
from typing import Protocol

import state


class Decision(Enum):
    HOLD = auto()
    ORIGINAL = auto()
    GREEN = auto()
    CANCELLED = auto()  # consult existing runner recovery, never retry here


class Scheduler(Protocol):
    def scheduled_for_ms(self) -> int:
        """Original scheduled time of this unique live PM run, stable on replay.

        The trusted scheduler must reject manual, stale and ambiguous runs.
        Never derive this from the wall clock, CLI, PR or local settings.
        """


def valid_slot(ms):
    if type(ms) is not int or ms <= 0 or ms % 60000:
        return False
    dt = datetime.fromtimestamp(ms // 1000, timezone.utc)
    return dt.minute == 23 and (dt.hour + 9) % 4 == 0


def reserve(db, slot, kind):
    # Caller supplies an exclusively managed, pre-provisioned shared SQLite
    # database. Never create/reset it here. It contains no PR or commit data.
    if (db.in_transaction or not db.execute("PRAGMA database_list").fetchone()[2]
            or db.execute("PRAGMA journal_mode").fetchone()[0] not in ("delete", "wal")
            or db.execute("PRAGMA synchronous").fetchone()[0] < 2):
        return Decision.HOLD
    db.execute("BEGIN IMMEDIATE")
    try:
        previous = db.execute("SELECT slot, kind FROM ci_claim").fetchall()
        if any(old > slot or (old == slot and role == kind) for old, role in previous):
            db.execute("ROLLBACK")
            return Decision.HOLD
        first = not any(old == slot for old, _ in previous)
        db.execute("INSERT INTO ci_claim(slot, kind) VALUES (?, ?)", (slot, kind))
        db.execute("COMMIT")  # durable before either delegation or the first GET
        return first
    except BaseException:
        # COMMIT may have succeeded before its acknowledgement was lost.
        try:
            if db.in_transaction:
                db.execute("ROLLBACK")
        except Exception:
            pass  # Preserve the original error or interruption.
        raise


def complete(data, key):
    rows = data[key]
    if not (isinstance(rows, list) and type(data["total_count"]) is int
            and 0 < len(rows) == data["total_count"] < 100):
        raise ValueError("unverified page")
    return rows


def check(scheduler: Scheduler, target_ms: int, db: sqlite3.Connection, kind: str, sha: str, *, required=None):
    """target_ms must be pinned by the reviewed caller, never by a local file.

    Schema: ci_claim(slot INTEGER NOT NULL, kind TEXT NOT NULL, PRIMARY KEY(slot,kind)).
    Invoked only for an already eligible candidate under the existing daily caps.
    """
    try:
        slot = scheduler.scheduled_for_ms()
        if not (valid_slot(slot) and valid_slot(target_ms) and kind in ("design", "impl")
                and re.fullmatch("[0-9a-f]{40}", sha)):
            return Decision.HOLD
        first = reserve(db, slot, kind)
        if first is Decision.HOLD:
            return Decision.HOLD
        if slot != target_ms or not first:
            return Decision.ORIGINAL

        base = f"repos/kamonabe1927/Tsumugi/commits/{sha}/"
        checks = state.gh(base + "check-runs?per_page=100", paginate=False)
        status = state.gh(base + "status?per_page=100", paginate=False)
        runs = complete(checks, "check_runs")
        contexts = complete(status, "statuses")
        if (status["sha"] != sha or any(r["head_sha"] != sha for r in runs)
                or any(type(r["id"]) is not int or r["id"] <= 0 for r in runs)
                or any(not isinstance(r["context"], str) or not r["context"] for r in contexts)
                or len({r["id"] for r in runs}) != len(runs)
                or len({r["context"] for r in contexts}) != len(contexts)
                or not any(r["context"] == "Frozen guard (status)" for r in contexts)
                or status["state"] != "success" or any(r["state"] != "success" for r in contexts)
                or any(r["status"] != "completed" for r in runs)):
            return Decision.HOLD
        results = {r["conclusion"] for r in runs}
        if results == {"success"}:
            if required is not None:
                for name, issuer in required:
                    matches = [r for r in runs if r["name"] == name]
                    if len(matches) != 1:
                        return Decision.HOLD
                    actual = matches[0]["app"]["id"]
                    if type(actual) is not int or actual != issuer:
                        return Decision.HOLD
            return Decision.GREEN
        if results <= {"success", "cancelled"}:
            return Decision.CANCELLED
    except Exception:
        # No fallback after a possible read, even if its response was lost.
        pass
    return Decision.HOLD
