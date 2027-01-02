#!/usr/bin/env python3
"""凍結ガード: PR が凍結ファイルを変えていれば、kamonabe の許可があるかを確かめる。

規則の正本は docs/loop-guard.md §3。凍結するファイルの一覧は .github/frozen-paths.txt。
.github/workflows/frozen-guard.yml から pull_request_target で呼ばれ、main 側のこのスクリプトが動く。

環境変数:
    GITHUB_TOKEN  REPO  PR_NUMBER  HEAD_SHA  EVENT_ACTION
    GITHUB_EVENT_NAME  GITHUB_EVENT_PATH  GITHUB_REPOSITORY  GITHUB_REF
    GITHUB_SHA  GITHUB_WORKFLOW_SHA  GITHUB_WORKFLOW_REF
    FROZEN_FILE（省略時 .github/frozen-paths.txt）

対象はイベントの PR 先端。成功と結果番号には判定前と発行直前の main 一致が必要。
main の照合不能・不一致や取消時の PR 詳細 503 では、信頼済み実行と対象を別途確認できた場合だけ
Frozen guard (status) の failure を一度試みる。番号は出さず、終了コードは 1。
対象不明なら書き込まない。発行後の例外では再送しない。
"""

from __future__ import annotations

import contextlib
import datetime
import fnmatch
import json
import os
import re
import sys
import urllib.error
import urllib.request

OWNER_ID = 19951033  # kamonabe（login ではなく user id で見分ける。loop-guard §2）
STATUS_CONTEXT = "Frozen guard (status)"
FROZEN_OK = "frozen-ok"
MANIFESTO_CHANGE = "manifesto-change"
CLASSES = ("guard", "manifesto")
# マニフェストの改訂は 1 回限りの許可にするため、issue を閉じる参照（Closes など）だけを数える（loop-guard §3.1）
LINK_RE = re.compile(r"\b(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?)\s+#(\d+)", re.I)


# ---------------------------------------------------------------- 判定（純粋関数）


def parse_frozen(text: str) -> list[tuple[str, str]]:
    """frozen-paths.txt を (区分, パターン) の一覧にする。書式の誤りは例外にする（甘く読まない）。"""
    rules = []
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.split("#", 1)[0].strip()
        if not line:
            continue
        parts = line.split()
        if len(parts) != 2 or parts[0] not in CLASSES:
            raise ValueError(f"frozen-paths.txt {n} 行目の書式が不正: {raw!r}")
        rules.append((parts[0], parts[1]))
    if not rules:
        raise ValueError("frozen-paths.txt に規則がありません")
    return rules


def matches(path: str, pattern: str) -> bool:
    if pattern.endswith("/**"):
        prefix = pattern[:-3]
        return path == prefix or path.startswith(prefix + "/")
    if any(ch in pattern for ch in "*?["):
        return fnmatch.fnmatchcase(path, pattern) and "/" not in path[len(pattern.split("*")[0]):]
    return path == pattern


def classify(paths: list[str], rules: list[tuple[str, str]]) -> dict[str, str]:
    """変更されたパスのうち凍結ファイルを {パス: 区分} にする。両方に当たれば guard を取る。"""
    out: dict[str, str] = {}
    for p in paths:
        hit = [c for c, pat in rules if matches(p, pat)]
        if "guard" in hit:
            out[p] = "guard"
        elif hit:
            out[p] = "manifesto"
    return out


def changed_paths(files: list[dict]) -> list[str]:
    """PR の files API の結果から、変更・追加・削除・改名の前後のパスをすべて取る。"""
    out = []
    for f in files:
        out.append(f["filename"])
        if f.get("previous_filename"):
            out.append(f["previous_filename"])
    return out


def labeled_by_owner(label: str, current_labels: list[str], events: list[dict], not_before: str | None = None) -> bool:
    """ラベルが今付いていて、最後にそのラベルを付けたのが kamonabe かどうか。

    not_before を渡したときは、そのラベルが not_before 以降に付けられたものだけを有効にする
    （PR の最新 commit が push される前に付けた許可を、新しい commit に引き継がないため）。
    """
    if label not in current_labels:
        return False
    last = None
    for e in events:
        if e.get("event") == "labeled" and (e.get("label") or {}).get("name") == label:
            last = e
    if not last or (last.get("actor") or {}).get("id") != OWNER_ID:
        return False
    if not_before is not None:
        return (last.get("created_at") or "") >= not_before
    return True


def head_pushed_at(check_suites: list[dict]) -> str | None:
    """最新 commit が push された時刻の代わりに、その commit の check suite の最も早い作成時刻を使う。

    commit の日付はエージェントが自由に決められるが、check suite の作成時刻は GitHub が付ける。
    """
    times = sorted(cs["created_at"] for cs in check_suites if cs.get("created_at"))
    return times[0] if times else None


def linked_issue_numbers(body: str | None) -> list[int]:
    return sorted({int(m) for m in LINK_RE.findall(body or "")})


def decide(
    frozen: dict[str, str],
    pr_frozen_ok: bool,
    manifesto_issues_ok: list[int],
) -> tuple[bool, str]:
    """(許可するか, 説明) を返す。"""
    if not frozen:
        return True, "凍結ファイルの変更なし"
    if pr_frozen_ok:
        return True, "kamonabe の frozen-ok あり"
    guard = sorted(p for p, c in frozen.items() if c == "guard")
    if guard:
        return False, "guard 区分の凍結ファイルを変えている（kamonabe の frozen-ok が要る）: " + ", ".join(guard)
    if manifesto_issues_ok:
        return True, "manifesto-change の issue を参照: " + ", ".join(f"#{n}" for n in manifesto_issues_ok)
    files = ", ".join(sorted(frozen))
    return False, "マニフェストを変えている（kamonabe の manifesto-change の issue の参照か frozen-ok が要る）: " + files


# ---------------------------------------------------------------- GitHub API


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def unsafe(value):
    if isinstance(value, str):
        return "FROZEN_STATUS_ID" in value or any(not c.isprintable() for c in value)
    if isinstance(value, list):
        return any(unsafe(v) for v in value)
    if isinstance(value, dict):
        return any(unsafe(k) or unsafe(v) for k, v in value.items())
    return False


def unique(pairs):
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ValueError
    return obj


def invalid_number(_):
    raise ValueError


def publish(req, body, head):
    # One POST only. Never follow redirects or print untrusted response data.
    with urllib.request.build_opener(NoRedirect()).open(req, timeout=30) as response:
        if type(response.status) is not int or response.status != 201 or response.geturl() != req.full_url:
            raise ValueError
        lengths = response.headers.get_all("Content-Length", [])
        data = response.read(65537)
        if lengths and lengths != [str(len(data))]:
            raise ValueError
    if len(data) > 65536:
        raise ValueError
    obj = json.loads(data.decode("utf-8"), object_pairs_hook=unique,
                     parse_constant=invalid_number, parse_float=invalid_number)
    if (type(obj) is not dict or unsafe(obj) or json.loads(req.data) != body
            or type(obj.get("id")) is not int or obj["id"] <= 0
            or obj.get("url") != req.full_url or obj.get("sha", head) != head
            or obj["target_url"] is not None
            or any(obj.get(k) != v for k, v in body.items())):
        raise ValueError
    return obj["id"]


class GitHub:
    def __init__(self, token: str, repo: str):
        self.token = token
        self.base = f"https://api.github.com/repos/{repo}"

    def call(self, method: str, path: str, body: dict | None = None, *, strict=False):
        req = urllib.request.Request(
            self.base + path,
            method=method,
            data=json.dumps(body).encode() if body is not None else None,
            headers={
                "Authorization": f"Bearer {self.token}",
                "Accept": "application/vnd.github+json",
                "X-GitHub-Api-Version": "2022-11-28",
            },
        )
        if method == "POST":
            return publish(req, body, path.rsplit("/", 1)[-1])
        if path.startswith("/git/") or strict:
            with urllib.request.build_opener(NoRedirect()).open(req, timeout=30) as r:
                if r.status != 200 or r.geturl() != req.full_url:
                    raise ValueError
                return json.loads(r.read().decode("utf-8"), object_pairs_hook=unique,
                                  parse_constant=invalid_number)
        with urllib.request.urlopen(req, timeout=30) as r:
            data = r.read()
        return json.loads(data, object_pairs_hook=unique, parse_constant=invalid_number) if data else None

    def pages(self, path: str, limit: int = 30) -> list:
        out = []
        sep = "&" if "?" in path else "?"
        for page in range(1, limit + 1):
            got = self.call("GET", f"{path}{sep}per_page=100&page={page}")
            out.extend(got)
            if len(got) < 100:
                break
        return out


def oid(value):
    if not re.fullmatch(r"[0-9a-f]{40}", value) or value == "0" * 40:
        raise ValueError
    return value


def trusted_runtime(env):
    repo = "kamonabe1927/Tsumugi"
    ref = "refs/heads/main"
    workflow = env["GITHUB_WORKFLOW_SHA"]
    oid(workflow)
    if (env["GITHUB_EVENT_NAME"] != "pull_request_target"
            or env["REPO"] != repo or env["GITHUB_REPOSITORY"] != repo
            or env["GITHUB_REF"] != ref
            or env["GITHUB_WORKFLOW_REF"] != f"{repo}/.github/workflows/frozen-guard.yml@{ref}"
            or env["GITHUB_SHA"] != workflow):
        raise ValueError
    return workflow


def main_matches(gh, workflow):
    ref = "refs/heads/main"
    try:
        current = gh.call("GET", "/git/ref/heads/main")
        return (current["ref"] == ref and current["object"]["type"] == "commit"
                and oid(current["object"]["sha"]) == workflow)
    except Exception:
        return False


def target(gh, repo, pr_no, head):
    pr = gh.call("GET", f"/pulls/{pr_no}", strict=True)
    return validate(pr, repo, pr_no, head)


def validate(pr, repo, pr_no, head):
    if (type(pr["number"]) is not int or pr["number"] != pr_no or pr["state"] != "open"
            or pr["head"]["sha"] != head or pr["base"]["ref"] != "main"
            or pr["base"]["repo"]["full_name"] != repo or type(pr["labels"]) is not list):
        raise ValueError
    return pr


def sync_label(gh, repo, number, head):
    with open(os.environ["GITHUB_EVENT_PATH"], encoding="utf-8") as source:
        event = json.load(source, object_pairs_hook=unique, parse_constant=invalid_number)
    snapshot = event["pull_request"]
    if (event["action"] != "synchronize" or type(event["number"]) is not int
            or event["number"] != number or number <= 0
            or event["repository"]["full_name"] != repo or snapshot["head"]["sha"] != head
            or snapshot["base"]["repo"]["full_name"] != repo or snapshot["base"]["ref"] != "main"
            or not any(x["name"] == FROZEN_OK for x in snapshot["labels"])):
        raise ValueError
    # Never retry DELETE. Require a single, complete history page and recheck.
    def old():
        events = gh.call("GET", f"/issues/{number}/events?per_page=100", strict=True)
        if type(events) is not list or len(events) >= 100:
            raise ValueError
        changes = [e for e in events if e["event"] in ("labeled", "unlabeled")
                   and e["label"]["name"] == FROZEN_OK]
        if not changes or changes[-1]["event"] != "labeled":
            raise ValueError
        if changes[-1]["actor"]["id"] != OWNER_ID:
            raise ValueError
        stamps = [e["created_at"] for e in changes]
        if stamps != sorted(set(stamps)):
            raise ValueError
        return changes[-1]
    first = old()
    suites = gh.call("GET", f"/commits/{head}/check-suites?per_page=100", strict=True)
    items = suites["check_suites"]
    if not items or type(suites["total_count"]) is not int or suites["total_count"] != len(items):
        raise ValueError
    times = [item["created_at"] for item in items] + [first["created_at"]]
    if not all(re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ", t) for t in times):
        raise ValueError
    for stamp in times:
        datetime.datetime.strptime(stamp, "%Y-%m-%dT%H:%M:%SZ")
    if first["created_at"] >= min(times[:-1]):
        raise ValueError
    current = target(gh, repo, number, head)
    if not any(x["name"] == FROZEN_OK for x in current["labels"]) or old() != first:
        raise ValueError
    gh.call("DELETE", f"/issues/{number}/labels/{FROZEN_OK}")


def deny_unverified_base(gh, env, workflow, pr_no, head, *, alternate=False, sync=False):
    # A negative status is still a write. Require independent event and PR evidence.
    if trusted_runtime(env) != workflow or pr_no <= 0:
        raise ValueError
    with open(env["GITHUB_EVENT_PATH"], encoding="utf-8") as source:
        event = json.load(source, object_pairs_hook=unique, parse_constant=invalid_number)
    repo = env["REPO"]
    action = env["EVENT_ACTION"]
    base = event["pull_request"]["base"]
    if (action not in {"opened","synchronize","reopened","edited","labeled","unlabeled"}
            or event["action"] != action or type(event["number"]) is not int
            or event["number"] != pr_no or event["repository"]["full_name"] != repo
            or event["pull_request"]["head"]["sha"] != head
            or base["repo"]["full_name"] != repo or base["ref"] != "main" or oid(base["sha"]) == head):
        raise ValueError
    cancellation = action == "unlabeled" and event["label"]["name"] == FROZEN_OK
    if base["sha"] != workflow:
        if not cancellation:
            raise ValueError
        ancestor = oid(base["sha"])
        compare = gh.call("GET", f"/compare/{ancestor}...{workflow}?per_page=1", strict=True)
        if (compare["status"] != "ahead" or compare["base_commit"]["sha"] != ancestor
                or compare["merge_base_commit"]["sha"] != ancestor):
            raise ValueError
    if not alternate:
        try:
            pr = target(gh, repo, pr_no, head)
        except urllib.error.HTTPError as exc:
            if exc.code != 503:
                raise
            alternate = True
    if alternate:
        if not cancellation:
            raise ValueError
        rows = gh.call("GET", "/pulls?state=open&base=main&per_page=100", strict=True)
        [row] = [r for r in rows if r["number"] == pr_no]
        pr = validate(row, repo, pr_no, head)
    if action == "synchronize" and any(x["name"] == FROZEN_OK for x in pr["labels"]):
        if not sync or alternate:
            raise ValueError
        sync_label(gh, repo, pr_no, head)
        pr = target(gh, repo, pr_no, head)
    if cancellation or action == "synchronize":
        if any(label["name"] == FROZEN_OK for label in pr["labels"]):
            raise ValueError
    gh.call("POST", f"/statuses/{head}", {
        "state": "failure", "context": STATUS_CONTEXT,
        "description": "実行基点または対象の通常照合を完了できませんでした",
    })
    return 1, None


def evaluate():
    env = os.environ
    gh = GitHub(env["GITHUB_TOKEN"], env["REPO"])
    pr_no = int(env["PR_NUMBER"])
    head = env["HEAD_SHA"]
    action = env.get("EVENT_ACTION", "")

    oid(head)
    base = trusted_runtime(env)
    if not main_matches(gh, base):
        return deny_unverified_base(gh, env, base, pr_no, head, sync=True)

    def status(ok: bool, msg: str) -> int:
        return gh.call("POST", f"/statuses/{head}", {
            "state": "success" if ok else "failure",
            "context": STATUS_CONTEXT,
            "description": msg[:139],
        })

    try:
        pr = target(gh, env["REPO"], pr_no, head)
    except urllib.error.HTTPError as exc:
        if exc.code != 503:
            raise
        return deny_unverified_base(gh, env, base, pr_no, head, alternate=True)
    if action == "synchronize" and any(x["name"] == FROZEN_OK for x in pr["labels"]):
        sync_label(gh, env["REPO"], pr_no, head)
        pr = target(gh, env["REPO"], pr_no, head)
        if any(x["name"] == FROZEN_OK for x in pr["labels"]):
            raise ValueError
    decided = False
    try:
        with open(env.get("FROZEN_FILE", ".github/frozen-paths.txt"), encoding="utf-8") as fp:
            rules = parse_frozen(fp.read())
        labels = [lb["name"] for lb in pr.get("labels", [])]

        files = gh.pages(f"/pulls/{pr_no}/files")
        if len(files) != pr.get("changed_files"):
            # files API は 3000 件までしか返さない。全部を見られないときは通さない
            raise RuntimeError(f"変更ファイルを全部読めません（{len(files)} / {pr.get('changed_files')} 件）")
        frozen = classify(changed_paths(files), rules)
        pr_ok = False
        issues_ok: list[int] = []
        if frozen:
            suites = gh.call("GET", f"/commits/{head}/check-suites?per_page=100").get("check_suites", [])
            pushed = head_pushed_at(suites)
            if pushed is None:
                raise RuntimeError("最新 commit の push の時刻（check suite）が見つかりません")
            pr_ok = labeled_by_owner(FROZEN_OK, labels, gh.pages(f"/issues/{pr_no}/events"), pushed)
            if not pr_ok:
                for n in linked_issue_numbers(pr.get("body")):
                    try:
                        issue = gh.call("GET", f"/issues/{n}")
                    except urllib.error.HTTPError:
                        continue
                    if issue.get("pull_request") or issue.get("state") != "open":
                        continue
                    if (issue.get("user") or {}).get("id") != OWNER_ID:
                        continue
                    ilabels = [lb["name"] for lb in issue.get("labels", [])]
                    if labeled_by_owner(MANIFESTO_CHANGE, ilabels, gh.pages(f"/issues/{n}/events")):
                        issues_ok.append(n)
        ok, msg = decide(frozen, pr_ok, issues_ok)
        decided = True
    except Exception:  # 判定不能時も既存どおり failure を発行する
        ok, msg = False, "判定できませんでした"

    trusted_message = decided and not unsafe(msg)
    if not trusted_message:
        ok, msg = False, "判定できませんでした"
    if trusted_runtime(env) != base:
        raise ValueError
    if not main_matches(gh, base):
        return deny_unverified_base(gh, env, base, pr_no, head)
    result = status(ok, msg)
    return (0 if ok else 1), (result if trusted_message else None)


@contextlib.contextmanager
def quiet_job():
    # Single-process CLI. Suppress Python prints and direct writes to fd 1/2.
    with open(os.devnull, "w") as sink, contextlib.ExitStack() as stack:
        for fd in (1, 2):
            saved = os.dup(fd)
            stack.callback(os.close, saved)
            stack.callback(os.dup2, saved, fd)
            os.dup2(sink.fileno(), fd)
        # ExitStack restores the Python references first, drains their buffers
        # into devnull even on exceptions, then restores the two descriptors.
        for stream in (sys.stdout, sys.stderr, sys.__stdout__, sys.__stderr__):
            if stream is not None:
                stack.callback(stream.flush)
        stack.enter_context(contextlib.redirect_stdout(sink))
        stack.enter_context(contextlib.redirect_stderr(sink))
        yield


def main() -> int:
    try:
        with quiet_job():
            code, result = evaluate()
        if result is not None:
            if type(result) is not int or result <= 0:
                return 1
            print(f"FROZEN_STATUS_ID={result}", flush=True)
    except Exception:
        print("commit status の発行結果を確認できませんでした", file=sys.stderr)
        return 1
    return code


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception:
        sys.exit(1)
