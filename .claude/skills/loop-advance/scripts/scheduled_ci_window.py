"""Synchronous entry disabled until frozen deployment. Call once after existing recovery and selection.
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

    def consume(self, target, kind, sha, required=None):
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
            if required is not None:
                import time
                if not target <= time.time_ns() // 1000000 < target + WINDOW_MS:
                    return ci.Decision.HOLD
            return ci.check(_Slot(target), target, db, kind, sha, required=required)


def check(automation_id, target, ledger, kind, sha, reviewed, *, required=None):
    """Only a reviewed synchronous caller may pin the automation and target.

    Caller must stop on suspected restore or restart. A non-PM can also
    match. CLI failure, skipped/missing target or eviction beyond 100 rows
    can block normal rounds. Disconnect immediately after the target or skip.
    The frozen target is never inferred from time. Wall time limits entry and reservation.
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
        result = ledger.consume(target, kind, sha, required)
        # A racing second role must not fall through to another pair of reads.
        return ci.Decision.HOLD if result is ci.Decision.ORIGINAL else result
    except Exception:
        return ci.Decision.HOLD
WINDOW_MS = 90 * 60000


NAMES = frozenset(("Lint (fmt + clippy)", "Loop scripts (python)", "Test (ubuntu-latest)",
                   "Test (macos-latest)", "Test (windows-latest)", "MSRV (1.97.0)", "Coverage"))


def trial(target, automation_id, ledger, rules, kind, head, reviewed):
    """Direct PM call. Pin all seven issuer pairs before the approved window."""
    import time
    try:
        if not ci.valid_slot(target):
            return ci.Decision.HOLD
        now = time.time_ns() // 1000000
        if not target <= now < target + WINDOW_MS:
            return ci.Decision.ORIGINAL
        if type(ledger) is not Ledger:
            return ci.Decision.HOLD
        ledger.verify()
        ledger.path.with_name("entered").mkdir(mode=0o700)
        required = tuple(rules)
        if (len(required) != 7 or {n for n, _ in required} != NAMES
                or any(type(i) is not int or i <= 0 for _, i in required)):
            return ci.Decision.HOLD
        result = check(automation_id, target, ledger, kind, head, reviewed, required=required)
        return ci.Decision.HOLD if result is ci.Decision.ORIGINAL else result
    except Exception:
        return ci.Decision.HOLD


# Runtime binding only. Never provision DEPLOYMENT here. The CLI is disabled.
DEPLOYMENT = None


def synchronous(fields):
    if DEPLOYMENT is None:
        return ci.Decision.ORIGINAL
    target, automation, ledger, rules = DEPLOYMENT
    import state
    if type(state.LINK_PR) is not int or state.LINK_PR <= 0 or not fields:
        return ci.Decision.HOLD
    if fields[0] != str(state.LINK_PR):
        return ci.Decision.ORIGINAL if fields[0].isascii() and fields[0].isdecimal() else ci.Decision.HOLD
    if len(fields) != 4:
        return ci.Decision.HOLD
    kind, head, reviewed = fields[1:]
    return trial(target, automation, ledger, rules, kind, head, reviewed)


def from_state(data):
    import state
    rows = [r for r in data["open_loop_prs"] if r["number"] == state.LINK_PR]
    if len(rows) != 1 or data["halt"] != []:
        return ci.Decision.HOLD
    row = rows[0]
    if row["merge_candidate"] is not True or not row.get("linked_review"):
        return ci.Decision.HOLD
    return synchronous([str(row["number"]), row["merge_kind"], row["head_sha"], row["linked_review"]])




def refresh(number, expected):
    """One target-only refresh. Caller already checked global halt and caps."""
    import state
    import time
    if DEPLOYMENT is None:
        return {"outside": True}
    if type(state.LINK_PR) is not int or state.LINK_PR <= 0:
        raise ValueError
    if not number.isascii() or not number.isdecimal() or str(int(number)) != number:
        raise ValueError
    if number != str(state.LINK_PR):
        return {"outside": True}
    target, _, ledger, _ = DEPLOYMENT
    if not ci.valid_slot(target):
        raise ValueError
    if not target <= time.time_ns() // 1000000 < target + WINDOW_MS:
        return {"outside": True}
    if type(ledger) is not Ledger or not re.fullmatch("[0-9a-f]{40}", expected):
        raise ValueError
    ledger.verify()
    ledger.path.with_name("refresh_started").mkdir(mode=0o700)
    if any(ledger.path.with_name(n).exists() for n in ("entered", "spent")):
        raise ValueError
    now = state.datetime.now(state.timezone.utc)
    prs, issues, merged, closed = state.collect(state.LINK_REPO, now, only=state.LINK_PR)
    data = state.judge(prs, issues, merged, now, closed)
    rows = data["open_loop_prs"]
    if len(rows) != 1 or rows[0]["head_sha"] != expected:
        raise ValueError
    keys = ("number", "merge_kind", "head_sha", "linked_review", "merge_candidate")
    return {"halt": data["halt"], "open_loop_prs": [{k: rows[0][k] for k in keys}]}


def unique_fields(pairs):
    data = dict(pairs)
    if len(data) != len(pairs):
        raise ValueError
    return data


def receive(data):
    if type(data) is not dict:
        return ci.Decision.HOLD
    if set(data) == {"outside"} and data["outside"] is True:
        return ci.Decision.ORIGINAL
    if set(data) != {"halt", "open_loop_prs"}:
        return ci.Decision.HOLD
    result = from_state(data)
    return ci.Decision.HOLD if result is ci.Decision.ORIGINAL else result



# A separate frozen review pins the exact bytes of a randomized private bundle.
# Never authorize a run from the file alone. No provisioner in this module.
PRIVATE_PIN = None


def private_binding():
    import hashlib
    import hmac
    import state
    if PRIVATE_PIN is None:
        if state.LINK_PR is not None:
            raise ValueError
        return None
    if type(state.LINK_PR) is not int or state.LINK_PR <= 0:
        raise ValueError
    folder = Path.home() / ".local/share/tsumugi-ci"
    if folder.resolve(strict=True) != folder:
        raise ValueError
    info = folder.stat()
    if info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) != 0o700:
        raise ValueError
    fd = os.open(folder / "binding.json", os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as stream:
        info = os.fstat(stream.fileno())
        if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1
                or info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) != 0o600):
            raise ValueError
        raw = stream.read(8193)
    if len(raw) > 8192 or not hmac.compare_digest(hashlib.sha256(raw).digest(), PRIVATE_PIN):
        raise ValueError
    cfg = json.loads(raw, object_pairs_hook=unique_fields)
    if set(cfg) != {"nonce","pr","slot","automation","device","inode","rules"}:
        raise ValueError
    if (type(cfg["pr"]) is not int or cfg["pr"] != state.LINK_PR
            or not re.fullmatch("[0-9a-f]{64}", cfg["nonce"])
            or not ci.valid_slot(cfg["slot"])
            or not re.fullmatch("[A-Za-z0-9][A-Za-z0-9_:-]{0,127}", cfg["automation"])
            or any(type(cfg[k]) is not int or cfg[k] <= 0 for k in ("device","inode"))
            or set(cfg["rules"]) != NAMES
            or any(type(v) is not int or v <= 0 for v in cfg["rules"].values())):
        raise ValueError
    ledger = Ledger(folder / "ledger", cfg["device"], cfg["inode"])
    return cfg["slot"], cfg["automation"], ledger, tuple(cfg["rules"].items())


def dispatch(args, source):
    global DEPLOYMENT
    try:
        DEPLOYMENT = private_binding()
        if args == ["--refresh"]:
            if DEPLOYMENT is None:
                return json.dumps({"outside": True})
            return json.dumps(refresh(*source.readline(128).split()))
        if args:
            return "HOLD"
        return receive(json.load(source, object_pairs_hook=unique_fields)).name
    except Exception:
        return "HOLD"


def entry(args, source):
    if args == ["--refresh"] and not stat.S_ISFIFO(os.fstat(1).st_mode):
        return "HOLD"
    # No approved local transport without automation identity in argv.
    import state
    if PRIVATE_PIN is not None or state.LINK_PR is not None:
        return "HOLD"
    return dispatch(args, source)


if __name__ == "__main__":
    import sys
    print(entry(sys.argv[1:], sys.stdin))
