"""Private observation only. Run an approved copy outside the checkout."""
import collections
import json
import os
from pathlib import Path
import re
import sqlite3
import stat
import sys
import time
import uuid

ROOT = Path.home() / ".tsumugi-observe"
ROLES = "design impl senior gate decision verify morning gemini other".split()
RESULTS = "ok findings doubt returned error unknown".split()


def db_open():
    os.umask(0o077)
    ROOT.mkdir(mode=0o700, exist_ok=True)
    path = ROOT / "events-v2.db"
    for p, mode in [(ROOT, stat.S_IFDIR | 0o700), (path, stat.S_IFREG | 0o600)]:
        try:
            s = p.lstat()
        except FileNotFoundError:
            if p == path:
                continue
            raise
        if s.st_uid != os.getuid() or s.st_mode != mode or (p == path and s.st_nlink != 1):
            raise ValueError
    db = sqlite3.connect(path, timeout=0.3)
    db.execute("""CREATE TABLE IF NOT EXISTS runs(
        id TEXT PRIMARY KEY, role TEXT, pr INTEGER, cycle INTEGER, parent TEXT,
        stamp INTEGER, base TEXT, head TEXT, result TEXT,
        result_id INTEGER, after_base TEXT, after_head TEXT, conflict INTEGER DEFAULT 0, drift INTEGER DEFAULT 0,
        UNIQUE(role,cycle))""")
    db.row_factory = sqlite3.Row
    return db


def oid(value):
    if value == "-":
        return None
    if not re.fullmatch("[0-9a-f]{40}", value):
        raise ValueError
    return value


def number(value):
    if not re.fullmatch("[1-9][0-9]{0,17}", value):
        raise ValueError
    return int(value)


def optional(value):
    return None if value == "-" else number(value)


def conflict(db, key):
    db.execute("UPDATE runs SET conflict=1 WHERE id=?", (key,))


def begin(db, key, role, pr, parent, base, head):
    if not re.fullmatch("[a-f0-9]{32}", key) or role not in ROLES or role == "gemini":
        raise ValueError
    target = optional(pr)
    if parent != "-" and not re.fullmatch("[a-f0-9]{32}", parent):
        return None
    parent = None if parent == "-" else parent
    fields = (role, target, parent, oid(base), oid(head))
    with db:
        db.execute("BEGIN IMMEDIATE")
        old = db.execute("SELECT role,pr,parent,base,head,cycle,conflict FROM runs WHERE id=?", (key,)).fetchone()
        if old:
            if old["conflict"]:
                return None
            if tuple(old)[:5] != fields:
                conflict(db, key)
                return None
            return old["cycle"]
        if parent is not None:
            last = db.execute("""SELECT id,result,conflict FROM runs WHERE role=? AND pr=?
                               ORDER BY cycle DESC LIMIT 1""", (role, target)).fetchone()
            if (not last or last["id"] != parent or last["conflict"]
                    or last["result"] in (None, "unknown")):
                return None
        cycle = db.execute("SELECT coalesce(max(cycle),0)+1 FROM runs WHERE role=?",
                           (role,)).fetchone()[0]
        db.execute("""INSERT INTO runs(id,role,pr,parent,base,head,cycle,stamp)
                    VALUES(?,?,?,?,?,?,?,?)""", (key, *fields, cycle, time.time_ns()))
    return cycle


def issue_comment(url):
    if url == "-":
        return None, None
    match = re.fullmatch(
        r"https://github[.]com/kamonabe1927/Tsumugi/pull/([0-9]+)#issuecomment-([0-9]+)", url)
    if not match:
        raise ValueError
    return tuple(map(number, match.groups()))


def claim(db, key, comment):
    # Only issue comments in this repository. Other numeric ID namespaces are excluded.
    if comment is None:
        return
    db.execute("CREATE TABLE IF NOT EXISTS claims(comment INTEGER, run TEXT, PRIMARY KEY(comment,run))")
    db.execute("INSERT OR IGNORE INTO claims VALUES(?,?)", (comment, key))
    owners = db.execute("SELECT run FROM claims WHERE comment=?", (comment,)).fetchall()
    if len(owners) > 1:
        for owner in owners:
            conflict(db, owner[0])


def finish(db, key, role, pr, cycle, result, comment, base, head):
    if result not in RESULTS or role not in ROLES or role == "gemini":
        raise ValueError
    target = optional(pr)
    comment_pr, rid = issue_comment(comment)
    values = (result, rid, oid(base), oid(head))
    with db:
        db.execute("BEGIN IMMEDIATE")
        r = db.execute("SELECT * FROM runs WHERE id=?", (key,)).fetchone()
        if not r or r["conflict"]:
            return
        if (r["role"], r["pr"], r["cycle"]) != (role, target, number(cycle)):
            conflict(db, key)
            return
        if rid and comment_pr != target:
            conflict(db, key)
            return
        claim(db, key, rid)
        if r["result"] is not None:
            if tuple(r[k] for k in ("result", "result_id", "after_base", "after_head")) != values:
                conflict(db, key)
            return
        drift = any(a and b and a != b for a, b in zip((r["base"], r["head"]), values[2:]))
        db.execute("""UPDATE runs SET result=?,result_id=?,after_base=?,after_head=?,drift=?
                   WHERE id=?""", (*values, drift, key))


def gemini(db, pr, comment):
    target = number(pr)
    comment_pr, rid = issue_comment(comment)
    if not rid:
        raise ValueError
    key = "external-%d-%d" % (target, rid)
    with db:
        db.execute("BEGIN IMMEDIATE")
        db.execute("""INSERT OR IGNORE INTO runs(id,role,pr,result_id,stamp)
                   VALUES(?,'gemini',?,?,?)""", (key, target, rid, time.time_ns()))
        claim(db, key, rid)
        if target != comment_pr:
            conflict(db, key)


def summary(db):
    counts = collections.Counter()
    total = 0
    for r in db.execute("SELECT * FROM runs"):
        total += 1
        if r["conflict"]:
            counts["conflict"] += 1
        if not r["pr"]:
            counts["no_pr"] += 1
        if not all(r[k] for k in ("base", "head", "after_base", "after_head")):
            counts["no_version"] += 1
        if r["drift"]:
            counts["version_mismatch"] += 1
        if r["role"] == "gemini":
            counts["external_only"] += 1
        elif r["result"] in (None, "error", "unknown"):
            counts["no_result"] += 1
        if r["role"] in ("senior", "gate") and not r["result_id"]:
            # A missing link says nothing about whether a comment was posted.
            counts["no_comment"] += 1
            if r["conflict"]:
                reason = "conflicting_binding"
            elif not r["pr"]:
                reason = "pr_unknown"
            elif r["result"] in (None, "error", "unknown"):
                reason = "result_unavailable"
            else:
                reason = "url_absent_or_unverified"
            counts["no_comment." + reason] += 1
        if r["role"] in ("senior", "gemini"):
            counts["no_pipe"] += 1
            counts["no_model_receipt"] += 1
    return dict(recorded=total, coverage="unknown", scope="all-v2", reasons=dict(counts))


def main(cmd, *args):
    if cmd == "id":
        print(uuid.uuid4().hex)
        return
    db = db_open()
    if cmd == "begin":
        cycle = begin(db, *args)
        if cycle:
            print(cycle)
    elif cmd == "end":
        finish(db, *args)
    elif cmd == "gemini":
        gemini(db, *args)
    elif cmd == "summary":
        print(json.dumps(summary(db), sort_keys=True))
    else:
        raise ValueError


if __name__ == "__main__":
    try:
        main(*sys.argv[1:])
    except Exception:
        sys.exit(1)  # Caller discards observation failure, never retries the role.
