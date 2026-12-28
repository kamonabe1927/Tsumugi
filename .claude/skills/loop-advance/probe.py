"""One-shot local PM preflight. After the initial gate passes, consume the
owner-provided local configuration by unlinking it before parsing. No output,
project writes, or workflow actions."""
import json
import os
import signal
import stat
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

LOCAL = Path.home() / ".local/share/tsumugi-phase2c"


def require(value, reason):
    if not value:
        raise ValueError(reason)


class Stop(Exception):
    pass


def command(args):
    return subprocess.run(args, check=True, timeout=5, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL).stdout


ORCA = "orca"


def gate():
    try:
        command([str(LOCAL.parent / "tsumugi-migration-gate/gate.py")])
        limits = json.loads(command([ORCA, "account", "list", "--json"]))["result"]["rateLimits"]
        for provider in ("claude", "codex", "antigravity"):
            d = limits[provider]
            windows = [d["weekly"]]
            if provider == "claude":
                windows.append(d["fableWeekly"])
            if provider == "antigravity":
                windows.append(d["session"])
            windows.extend(x for x in d.values() if isinstance(x, dict) and "usedPercent" in x)
            if d["status"] != "ok" or any(type(w["usedPercent"]) not in (int, float)
                                          or not 0 <= w["usedPercent"] < 100 for w in windows):
                raise Stop
        return (limits["claude"].get("planType") == "max_20x"
                and limits["claude"].get("extraUsage") in (None, False))
    except Exception:
        raise Stop from None


def scheduled_slot(automation, terminal, workspace, page):
    require(automation and terminal and workspace, "SLOT_IDENTITY")
    matches = [r for r in page["runs"] if r.get("terminalSessionId") == terminal]
    require(matches, "SLOT_MISSING")
    require(len(matches) == 1, "SLOT_AMBIGUOUS")
    row = matches[0]
    require(sum(r.get("status") in ("running","dispatched") for r in page["runs"]) == 1,
            "SLOT_RUNNING_COUNT")
    require(row.get("workspaceId") == workspace and row.get("sessionKind") == "terminal",
            "SLOT_WORKSPACE")
    stamp = row.get("scheduledFor")
    require(sum(r.get("scheduledFor") == stamp for r in page["runs"]) == 1,
            "SLOT_CONFLICT")
    if (row["automationId"] != automation or row["trigger"] != "scheduled"
            or row["status"] not in ("running","dispatched") or row.get("scheduledTimezone") != "Asia/Tokyo"
            or type(stamp) is not int or stamp <= 0 or stamp % 60000):
        raise ValueError("SLOT_METADATA")
    dt = datetime.fromtimestamp(stamp // 1000, timezone.utc)
    if dt.minute != 23 or (dt.hour + 9) % 4:
        raise ValueError("SLOT_TIME")
    return stamp


def synchronous_pm(row, read, pm, cfg):
    handle = os.environ.get("ORCA_TERMINAL_HANDLE")
    if not handle or not row.get("terminalPtyId") or not all(
            type(row.get(k)) is int and row[k] > 0 for k in ("startedAt","launchedAt")):
        return False
    if not (pm["updatedAt"] == cfg["revision"] and pm["enabled"] is True
            and pm["agentId"] == "claude" and pm["reuseSession"] is False
            and pm["workspaceMode"] == "existing" and pm["timezone"] == "Asia/Tokyo"
            and pm["rrule"] == "23 0-20/4 * * *" and pm["workspaceId"] == row["workspaceId"]):
        return False
    data = read([ORCA, "terminal", "list", "--json"])["result"]
    if data["truncated"] is not False or len(data["terminals"]) != data["totalCount"]:
        return False
    caller, = [t for t in data["terminals"] if t["handle"] == handle
               or t.get("ptyId") == row["terminalPtyId"]]
    return (caller["handle"] == handle and caller["ptyId"] == row["terminalPtyId"]
            and caller["worktreeId"] == row["workspaceId"]
            and caller["connected"] is True and caller["orphaned"] is False)


def confirmed_route(pm, row, read, cfg):
    if not (pm["createdAt"] == cfg["created"] and pm["updatedAt"] == cfg["revision"]
            and pm["precheck"] is None and "loop-advance" in pm["prompt"]
            and "進行" in pm["name"] and "PM" in pm["name"]
            and pm["id"] == row["automationId"] and pm["workspaceId"] == row["workspaceId"]):
        return False
    record = read([ORCA,"bot","item","show",str(cfg["item"]),"--after",str(cfg["cursor"]),"--json"])["result"]
    events = record["events"]
    answer, = [x for x in events if x["id"] == cfg["event"]]
    data = answer["data"]
    question, = [x for x in events if x["id"] == data["answers"]]
    ask, = question["data"]["ask"]["questions"]
    options = [o["label"] for o in ask["options"]]
    return (record["item"]["number"] == cfg["item"] and answer["actor"]["kind"] == "owner"
            and answer["kind"] == question["kind"] == "commented"
            and question["at"] < answer["at"] == cfg["answered"]
            and data["answeredText"] == ask["prompt"]
            and all(k in ask["prompt"] for k in ("PM","追加利用","無効","Claude","Max"))
            and len(options) == 2 and options.count(data["text"]) == 1
            and options[0] == data["text"] and "同じ" in data["text"] and "のみ" in data["text"])



def probe():
    # The caller already consumed the separate launch ticket. A gate failure
    # leaves this configuration for operator cleanup, never for another launch.
    path = LOCAL / "probe.once"
    for node, match in ((LOCAL, stat.S_ISDIR), (path, stat.S_ISREG)):
        info = node.lstat()
        if not match(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077:
            return 1
    if not gate():
        return 1
    with path.open("rb") as f:
        path.unlink()
        cfg = json.load(f)
    if any(type(cfg[k]) is not int or cfg[k] <= 0 for k in ("item", "cursor", "scheduled")):
        return 1
    if not 0 <= time.time() * 1000 - cfg["scheduled"] < 4 * 3600000:
        return 1

    def read(args):
        if not gate():
            raise Stop
        return json.loads(command(args))

    settings = read([ORCA, "automations", "list", "--json"])["result"]["automations"]
    pm, = [p for p in settings if p["updatedAt"] == cfg["revision"]
           and p["createdAt"] == cfg["created"] and p["id"] == cfg["automation"]]
    page = read([ORCA, "automations", "runs", "--id", pm["id"], "--limit", "100",
                 "--json"])["result"]
    row, = [r for r in page["runs"] if r.get("status") in ("running", "dispatched")]
    stamp = scheduled_slot(pm["id"], row["terminalSessionId"], pm["workspaceId"], page)
    if not synchronous_pm(row, read, pm, cfg):
        return 1
    if stamp != cfg["scheduled"] or not confirmed_route(pm, row, read, cfg):
        return 1
    return 20


if __name__ == "__main__":
    try:
        approved_path = Path.home() / ".local/lib/tsumugi-phase2c/probe.py"
        if Path(__file__).absolute() != approved_path or approved_path.is_symlink():
            sys.exit(1)
        signal.signal(signal.SIGALRM, lambda *_: sys.exit(1))
        signal.alarm(30)
        code = probe()
    except Exception:
        code = 1
    sys.exit(code)
