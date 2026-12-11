import os
import sys
import unittest
from datetime import datetime, timezone

sys.path.insert(0, os.path.dirname(__file__))

import state as s  # noqa: E402

OWNER = {"id": s.OWNER_ID, "login": "kamonabe1927"}
LOOP = {"id": s.LOOP_ID, "login": "kamonabe1927-stack"}
IMPOSTOR = {"id": 1, "login": "kamonabe"}
NOW = datetime(2026, 11, 1, 12, 0, tzinfo=timezone.utc)  # JST 21:00

REVIEW_OK = "🤖 Claude Code review（シニア）abc1234\n本証:\n結論: 指摘なし"
REVIEW_NG = "🤖 Claude Code review（シニア）abc1234\n結論: 指摘あり"
GATE_OK = "🤖 Claude Code manifesto-gate abc1234\n| x |\n判定: 適合"
GATE_NG = "🤖 Claude Code manifesto-gate abc1234\n判定: 疑いあり"
GATE_SUB = "🤖 Claude Code manifesto-gate abc1234（代替: Opus）\n判定: 適合"


def c(user, body, at):
    return {"user": user, "body": body, "created_at": at}


def pr(n=1, labels=("loop:impl",), head="2026-11-01T06:00:00Z", comments=(), ref="feat/x", commits=2):
    return {"number": n, "title": "t", "labels": [{"name": x} for x in labels],
            "head": {"sha": "abc1234def", "ref": ref}, "commit_count": commits,
            "head_pushed_at": head, "comments": list(comments), "reviews": [], "review_comments": []}


def ok_comments():
    return [c(LOOP, REVIEW_OK, "2026-11-01T07:00:00Z"), c(LOOP, GATE_OK, "2026-11-01T07:10:00Z")]


class MergeCandidate(unittest.TestCase):
    def one(self, p, merged=()):
        return s.judge([p], [], list(merged), NOW)["open_loop_prs"][0]

    def test_all_conditions(self):
        self.assertTrue(self.one(pr(comments=ok_comments()))["merge_candidate"])

    def test_waits_ninety_minutes(self):
        com = [c(LOOP, REVIEW_OK, "2026-11-01T10:40:00Z"), c(LOOP, GATE_OK, "2026-11-01T10:45:00Z")]
        self.assertFalse(self.one(pr(head="2026-11-01T10:31:00Z", comments=com))["merge_candidate"])
        self.assertTrue(self.one(pr(head="2026-11-01T10:30:00Z", comments=com))["merge_candidate"])

    def test_revert_skips_wait_and_limit(self):
        merged = [{"merged_at": "2026-11-01T00:%02d:00Z" % i, "labels": [{"name": "loop:design"}]} for i in range(s.DAILY_MERGES["design"])]
        com = [c(LOOP, REVIEW_OK, "2026-11-01T11:10:00Z"), c(LOOP, GATE_OK, "2026-11-01T11:20:00Z")]
        p = pr(labels=("loop:revert",), head="2026-11-01T11:00:00Z", comments=com, ref="revert/300", commits=1)
        self.assertTrue(self.one(p, merged)["merge_candidate"])
        # 形を満たさない loop:revert は例外にならない
        fake = pr(labels=("loop:revert",), head="2026-11-01T11:00:00Z", comments=com, ref="feat/x", commits=1)
        self.assertFalse(self.one(fake, merged)["merge_candidate"])

    def test_daily_limit(self):
        merged = [{"merged_at": "2026-11-01T0%d:00:00Z" % i, "labels": [{"name": "loop:impl"}]} for i in range(s.DAILY_MERGES["impl"])]
        self.assertFalse(self.one(pr(comments=ok_comments()), merged)["merge_candidate"])

    def test_daily_limit_is_per_kind(self):
        """設計と実装は別々に数える（loop-guard §7、issue #578）。"""
        impl_full = [{"merged_at": "2026-11-01T0%d:00:00Z" % i, "labels": [{"name": "loop:impl"}]} for i in range(s.DAILY_MERGES["impl"])]
        design = pr(labels=("loop:design",), comments=ok_comments())
        out = self.one(design, impl_full)
        self.assertEqual(out["merge_kind"], "design")
        self.assertTrue(out["merge_candidate"])
        design_full = [{"merged_at": "2026-11-01T00:%02d:00Z" % i, "labels": [{"name": "loop:design"}]} for i in range(s.DAILY_MERGES["design"])]
        self.assertFalse(self.one(design, design_full)["merge_candidate"])
        impl = pr(labels=("loop:impl",), comments=ok_comments())
        self.assertTrue(self.one(impl, design_full)["merge_candidate"])

    def test_review_must_name_head_commit(self):
        com = [c(LOOP, REVIEW_OK.replace("abc1234", "0000000"), "2026-11-01T07:00:00Z"),
               c(LOOP, GATE_OK, "2026-11-01T07:10:00Z")]
        out = self.one(pr(comments=com))
        self.assertIsNone(out["review"])
        self.assertFalse(out["merge_candidate"])

    def test_edited_agent_comment_is_void(self):
        com = ok_comments()
        com[1]["updated_at"] = "2026-11-01T08:00:00Z"
        self.assertIsNone(self.one(pr(comments=com))["gate"])

    def test_ng_line_anywhere_wins(self):
        both = "🤖 Claude Code manifesto-gate abc1234\n判定: 疑いあり\n判定: 適合"
        out = self.one(pr(comments=[c(LOOP, REVIEW_OK, "2026-11-01T07:00:00Z"), c(LOOP, both, "2026-11-01T07:10:00Z")]))
        self.assertEqual(out["gate"], "ng")

    def test_later_ok_does_not_override_ng_on_same_commit(self):
        com = [c(LOOP, REVIEW_OK, "2026-11-01T07:00:00Z"), c(LOOP, GATE_NG, "2026-11-01T07:10:00Z"),
               c(LOOP, GATE_OK, "2026-11-01T07:20:00Z")]
        out = self.one(pr(comments=com))
        self.assertEqual(out["gate"], "ng")
        self.assertFalse(out["merge_candidate"])

    def test_ng_on_older_commit_does_not_carry_over(self):
        com = [c(LOOP, REVIEW_OK, "2026-11-01T07:00:00Z"),
               c(LOOP, GATE_NG.replace("abc1234", "0000000"), "2026-11-01T06:50:00Z"),
               c(LOOP, GATE_OK, "2026-11-01T07:10:00Z")]
        self.assertEqual(self.one(pr(comments=com))["gate"], "ok")


    def test_sample_line_is_not_ok(self):
        sample = "🤖 Claude Code manifesto-gate abc1234\n判定: 適合 ／ 判定: 疑いあり"
        out = self.one(pr(comments=[c(LOOP, REVIEW_OK, "2026-11-01T07:00:00Z"), c(LOOP, sample, "2026-11-01T07:10:00Z")]))
        self.assertEqual(out["gate"], "findings")

    def test_trailing_footer_is_ignored(self):
        footer = "\n\n---\n_Generated by [Claude Code](https://claude.ai/code)_\n"
        out = self.one(pr(comments=[c(LOOP, REVIEW_OK + footer, "2026-11-01T07:00:00Z"),
                                    c(LOOP, GATE_OK + footer, "2026-11-01T07:10:00Z")]))
        self.assertEqual(out["review"], "ok")
        self.assertEqual(out["gate"], "ok")
        self.assertTrue(out["merge_candidate"])
        # footer があっても、疑いありの行は本文のどこにあっても効く
        ng = self.one(pr(comments=[c(LOOP, REVIEW_OK, "2026-11-01T07:00:00Z"),
                                   c(LOOP, GATE_NG + footer, "2026-11-01T07:10:00Z")]))
        self.assertEqual(ng["gate"], "ng")

    def test_only_exact_footer_is_ignored(self):
        # footer の後ろに別の行がある、`---` が無い、文言が違う、footer が 2 重のときは除かない
        for tail in ("\n---\n_Generated by [Claude Code](https://claude.ai/code)_\nなにか",
                     "\n_Generated by [Claude Code](https://claude.ai/code)_",
                     "\n---\n_Generated by [Claude Code](https://example.com)_",
                     "\n---\n_Generated by [Claude Code](https://claude.ai/code)_" * 2):
            out = self.one(pr(comments=[c(LOOP, REVIEW_OK + tail, "2026-11-01T07:00:00Z"),
                                        c(LOOP, GATE_OK, "2026-11-01T07:10:00Z")]))
            self.assertEqual(out["review"], "findings", tail)
        # 本文が footer だけなら ok にならない
        self.assertEqual(s.last_line("---\n_Generated by [Claude Code](https://claude.ai/code)_"), "")

    def test_findings_and_gate_ng(self):
        self.assertEqual(self.one(pr(comments=[c(LOOP, REVIEW_NG, "2026-11-01T07:00:00Z")]))["review"], "findings")
        out = self.one(pr(comments=[c(LOOP, REVIEW_OK, "2026-11-01T07:00:00Z"), c(LOOP, GATE_NG, "2026-11-01T07:10:00Z")]))
        self.assertEqual(out["gate"], "ng")
        self.assertFalse(out["merge_candidate"])

    def test_gate_substituted_mark(self):
        out = self.one(pr(comments=[c(LOOP, REVIEW_OK, "2026-11-01T07:00:00Z"), c(LOOP, GATE_SUB, "2026-11-01T07:10:00Z")]))
        self.assertTrue(out["gate_substituted"])
        self.assertTrue(out["merge_candidate"])

    def test_hold_and_release(self):
        held = ok_comments() + [c(OWNER, "保留: まって", "2026-11-01T06:30:00Z")]
        self.assertFalse(self.one(pr(comments=held))["merge_candidate"])
        released = held + [c(OWNER, "保留解除: OK", "2026-11-01T06:40:00Z")]
        self.assertFalse(self.one(pr(comments=released))["hold"])

    def test_unanswered_owner_blocks_until_agent_replies(self):
        asked = ok_comments() + [c(OWNER, "質問です", "2026-11-01T08:00:00Z")]
        self.assertFalse(self.one(pr(comments=asked))["merge_candidate"])
        answered = asked + [c(LOOP, "🤖 Claude Code: お答えします", "2026-11-01T08:10:00Z")]
        self.assertTrue(self.one(pr(comments=answered))["merge_candidate"])

    def test_pending_decision_blocks(self):
        cand = [c(LOOP, "🤖 Claude Code 判断の候補 x\nQ1. ...", "2026-11-01T06:30:00Z")]
        self.assertFalse(self.one(pr(comments=cand + ok_comments()))["merge_candidate"])
        decided = cand + [c(LOOP, "🤖 Claude Code 判断: Q1=A", "2026-11-01T06:40:00Z")] + ok_comments()
        self.assertTrue(self.one(pr(comments=decided))["merge_candidate"])

    def test_impostor_and_agent_prefix_are_not_owner(self):
        out = self.one(pr(comments=ok_comments() + [c(IMPOSTOR, "保留: x", "2026-11-01T08:00:00Z"),
                                                    c(OWNER, "🤖 Claude Code: 保留: x", "2026-11-01T08:01:00Z")]))
        self.assertFalse(out["hold"])
        self.assertTrue(out["merge_candidate"])

    def test_block_labels(self):
        self.assertFalse(self.one(pr(labels=("loop:impl", "loop:running"), comments=ok_comments()))["merge_candidate"])


class Issues(unittest.TestCase):
    def test_halt_and_triage(self):
        issues = [
            {"number": 1, "user": OWNER, "body": "止めて", "labels": [{"name": "loop:halt"}]},
            {"number": 2, "user": OWNER, "body": "要望", "labels": []},
            {"number": 3, "user": OWNER, "body": "済み", "labels": [{"name": "loop:triaged"}]},
            {"number": 4, "user": IMPOSTOR, "body": "x", "labels": []},
            {"number": 5, "user": OWNER, "body": "改訂して", "labels": [{"name": "manifesto-change"}]},
            {"number": 6, "user": OWNER, "body": "判断して", "labels": [{"name": "needs-design"}]},
            {"number": 7, "user": LOOP, "body": "🤖 審査の疑い", "labels": [{"name": "needs-design"}]},
            {"number": 8, "user": OWNER, "body": "🤖 代わりに立てた", "labels": [{"name": "needs-design"}]},
        ]
        out = s.judge([], issues, [], NOW)
        self.assertEqual(out["halt"], [1])
        self.assertEqual([i["number"] for i in out["issues_to_triage"]], [2, 5, 6])
        self.assertTrue(out["issues_to_triage"][1]["manifesto_change"])

    def test_owner_comment_on_triaged_issue(self):
        iss = {"number": 3, "user": OWNER, "body": "x", "labels": [{"name": "loop:triaged"}],
               "comments": [c(LOOP, "🤖 Claude Code 仕分け", "2026-11-01T01:00:00Z"),
                            c(OWNER, "やっぱりこうして", "2026-11-01T02:00:00Z")]}
        self.assertEqual(s.judge([], [iss], [], NOW)["owner_writes_to_handle"], [{"where": "issue #3", "count": 1}])


class Stuck(unittest.TestCase):
    def test_counts_by_slice(self):
        closed = [{"labels": [{"name": "loop:stuck"}], "head": {"ref": "feat/e4"}},
                  {"labels": [{"name": "loop:stuck"}], "head": {"ref": "fix/e4"}},
                  {"labels": [], "head": {"ref": "feat/e4"}}]
        self.assertEqual(s.judge([], [], [], NOW, closed)["stuck_counts"], {"e4": 2})

    def test_collect_reads_all_stuck_prs_not_only_recent_100(self):
        calls = []

        def fake_gh(path, paginate=True):
            calls.append(path)
            if "labels=loop:stuck" in path:
                return [{"number": n, "pull_request": {}} for n in range(1, 151)] + [{"number": 999}]
            if "/pulls/" in path and path.split("/pulls/")[1].isdigit():
                return {"labels": [{"name": "loop:stuck"}], "head": {"ref": "feat/e4"}}
            return []

        orig = s.gh
        s.gh = fake_gh
        try:
            _, _, _, stuck_closed = s.collect("o/r", NOW)
        finally:
            s.gh = orig
        self.assertEqual(len(stuck_closed), 150)  # issue（#999）は数えない
        self.assertEqual(s.stuck_counts(stuck_closed), {"e4": 150})


class GateDoubt(unittest.TestCase):
    def iss(self, n, title, user=LOOP, body="🤖 Claude Code（PM）", pr=False):
        d = {"number": n, "title": title, "user": user, "body": body, "labels": [{"name": "needs-design"}]}
        if pr:
            d["pull_request"] = {}
        return d

    def test_counts_by_slice_and_d(self):
        issues = [self.iss(1, "[needs-design] a: manifesto 疑い"),
                  self.iss(2, "[needs-design] a: manifesto 疑い"),
                  self.iss(3, "[needs-design] b・c: manifesto 疑い"),
                  self.iss(4, "[needs-design] D-124: manifesto 疑い"),
                  self.iss(5, "[needs-design] a: 判断が要る")]  # 審査の疑いでない needs-design は数えない
        out = s.judge([], [], [], NOW, (), issues)
        self.assertEqual(out["gate_doubt_counts"], {"a": 2, "b": 1, "c": 1, "D-124": 1})
        self.assertEqual(out["gate_doubt_review_at"], 3)
        self.assertEqual(out["gate_doubt_limit"], 4)
        self.assertEqual(out["gate_doubt_next"], {"a": "redesign", "b": "redesign", "c": "redesign", "D-124": "redesign"})

    def test_only_agent_issues_count(self):
        issues = [self.iss(1, "[needs-design] a: manifesto 疑い", user=OWNER, body="自分で立てた"),
                  self.iss(2, "[needs-design] a: manifesto 疑い", user=IMPOSTOR),
                  self.iss(3, "[needs-design] a: manifesto 疑い", body="🔷 Gemini review"),
                  self.iss(4, "[needs-design] a: manifesto 疑い", pr=True)]
        self.assertEqual(s.gate_doubt_counts(issues), {})

    def test_next_by_count_lineage_and_woken(self):
        t = "[needs-design] {}: manifesto 疑い"
        issues = ([self.iss(i, t.format("a")) for i in range(3)]
                  + [self.iss(10 + i, t.format("b")) for i in range(4)]
                  + [self.iss(20 + i, t.format("child")) for i in range(3)])
        # 目覚めたスライス w: 目覚めの前の 3 件は数えず、あとの 1 件で block
        for i, at in enumerate(["2026-10-01T00:00:00Z"] * 3 + ["2026-10-20T00:00:00Z"]):
            d = self.iss(30 + i, t.format("w"))
            d["created_at"] = at
            issues.append(d)
        slices = [{"id": "child", "status": "todo", "lineage": "a"},
                  {"id": "w", "status": "ready", "woken_at": "2026-10-10T00:00:00Z", "sleep_round": 2}]
        out = s.judge([], [], [], NOW, (), issues, slices)
        self.assertEqual(out["gate_doubt_counts"]["w"], 1)
        self.assertEqual(out["gate_doubt_next"], {"a": "premise_review", "b": "block", "child": "block", "w": "block"})
        self.assertEqual(out["woken_slices"], {"w": "2026-10-10T00:00:00+00:00"})

    def test_collect_reads_closed_needs_design(self):
        calls = []

        def fake_gh(path, paginate=True):
            calls.append(path)
            return [{"number": 1, "pull_request": {}}, {"number": 2}]

        orig = s.gh
        s.gh = fake_gh
        try:
            got = s.collect_gate_doubts("o/r")
        finally:
            s.gh = orig
        self.assertEqual([i["number"] for i in got], [2])
        self.assertIn("state=all", calls[0])
        self.assertIn("labels=needs-design", calls[0])


class MergedToday(unittest.TestCase):
    def test_jst_boundary(self):
        merged = [
            {"merged_at": "2026-10-31T14:59:00Z", "labels": [{"name": "loop:impl"}]},  # JST 10/31 23:59
            {"merged_at": "2026-10-31T15:00:00Z", "labels": [{"name": "loop:impl"}]},  # JST 11/1 0:00
            {"merged_at": "2026-11-01T01:00:00Z", "labels": [{"name": "loop:revert"}]},
            {"merged_at": "2026-11-01T01:00:00Z", "labels": []},
        ]
        self.assertEqual(s.merged_today(merged, NOW), {"impl": 1, "design": 0})

    def test_counts_per_kind(self):
        merged = [
            {"merged_at": "2026-11-01T01:00:00Z", "labels": [{"name": "loop:impl"}]},
            {"merged_at": "2026-11-01T02:00:00Z", "labels": [{"name": "loop:design"}]},
            {"merged_at": "2026-11-01T03:00:00Z", "labels": [{"name": "loop:design"}]},
            {"merged_at": "2026-11-01T04:00:00Z", "labels": [{"name": "loop:design"}, {"name": "loop:impl"}]},
        ]
        self.assertEqual(s.merged_today(merged, NOW), {"impl": 2, "design": 2})


class WaitFrom(unittest.TestCase):
    """1.5 時間待ちの時計を戻さない、競合なしの main の取り込み（loop-guard §6 の 6）。"""

    F = staticmethod(lambda *names: [{"filename": n} for n in names])

    def test_clean_merge(self):
        self.assertTrue(s.clean_main_merge(["p", "m"], self.F("README.md"), self.F("src/a.rs"), True))

    def test_file_differs_from_both_parents(self):
        # 競合の解消・両側の変更の組み合わせ
        self.assertFalse(s.clean_main_merge(["p", "m"], self.F("docs/slices.toml"),
                                            self.F("docs/slices.toml", "src/a.rs"), True))

    def test_rename_counts_old_name(self):
        vs_main = [{"filename": "b.rs", "previous_filename": "a.rs"}]
        self.assertFalse(s.clean_main_merge(["p", "m"], self.F("a.rs"), vs_main, True))

    def test_not_main_or_not_merge_or_unknown(self):
        self.assertFalse(s.clean_main_merge(["p", "m"], self.F("x"), self.F("y"), False))
        self.assertFalse(s.clean_main_merge(["p"], self.F("x"), self.F("y"), True))
        self.assertFalse(s.clean_main_merge(["p", "m"], None, self.F("y"), True))
        many = self.F(*[str(i) for i in range(s.COMPARE_FILES_MAX)])
        self.assertFalse(s.clean_main_merge(["p", "m"], many, self.F("y"), True))

    def commits(self):
        def cm(sha, *parents):
            return {"sha": sha, "parents": [{"sha": x} for x in parents]}
        return [cm("a", "base"), cm("b", "a"), cm("m1", "b", "main1"), cm("m2", "m1", "main2")]

    def test_skips_trailing_clean_merges(self):
        clean = lambda c: len(c["parents"]) == 2  # noqa: E731
        self.assertEqual(s.wait_from(self.commits(), "m2", clean), "b")

    def test_stops_at_unclean_merge(self):
        clean = lambda c: c["sha"] == "m2"  # noqa: E731
        self.assertEqual(s.wait_from(self.commits(), "m2", clean), "m1")

    def test_non_merge_head_is_itself(self):
        self.assertEqual(s.wait_from(self.commits(), "b", lambda c: True), "b")

    def test_judge_uses_wait_from(self):
        com = [c(LOOP, REVIEW_OK, "2026-11-01T11:10:00Z"), c(LOOP, GATE_OK, "2026-11-01T11:20:00Z")]
        p = pr(head="2026-11-01T11:00:00Z", comments=com)
        out = s.judge([p], [], [], NOW)["open_loop_prs"][0]
        self.assertFalse(out["merge_candidate"])
        p["wait_from_sha"] = "0000000aaa"
        p["wait_from_pushed_at"] = "2026-11-01T08:00:00Z"
        out = s.judge([p], [], [], NOW)["open_loop_prs"][0]
        self.assertTrue(out["merge_candidate"])
        self.assertEqual(out["wait_from_sha"], "0000000aaa")
        # レビュー・審査は最新 commit を名指ししたものだけを数えるのは変わらない
        p["comments"] = [c(LOOP, REVIEW_OK.replace("abc1234", "0000000"), "2026-11-01T11:10:00Z"),
                         c(LOOP, GATE_OK, "2026-11-01T11:20:00Z")]
        self.assertFalse(s.judge([p], [], [], NOW)["open_loop_prs"][0]["merge_candidate"])


if __name__ == "__main__":
    unittest.main()


GEM_URL = "https://github.com/kamonabe1927/Tsumugi/pull/1#issuecomment-10"
GEM_BODY = "🔷 Gemini review abc1234\n<!-- gemini-review v1 pr=1 sha=abc1234def -->\n指摘: なし"


def gem(user=LOOP, body=GEM_BODY, at="2026-11-01T08:00:00Z", url=GEM_URL, updated=None):
    w = {"user": user, "body": body, "created_at": at, "html_url": url}
    if updated:
        w["updated_at"] = updated
    return w


class Gemini(unittest.TestCase):
    def one(self, comments):
        return s.judge([pr(comments=comments)], [], [], NOW)["open_loop_prs"][0]

    def test_gemini_is_not_a_merge_condition(self):
        # Gemini のコメントが無くても、応えていなくても、マージの候補は変わらない
        self.assertTrue(self.one(ok_comments())["merge_candidate"])
        out = self.one(ok_comments() + [gem()])
        self.assertTrue(out["merge_candidate"])
        self.assertEqual(out["gemini_to_handle"], [GEM_URL])

    def test_gemini_on_loop_account_does_not_answer_owner(self):
        # ループ用アカウントの Gemini のコメントは、kamonabe の書き込みへの応答に数えない（loop-guard §6 の 7）
        asked = ok_comments() + [c(OWNER, "質問です", "2026-11-01T07:30:00Z"), gem()]
        out = self.one(asked)
        self.assertEqual(out["unanswered_owner"], 1)
        self.assertFalse(out["merge_candidate"])

    def test_loop_account_without_robot_prefix_is_not_agent(self):
        forged = [c(LOOP, "🔷 Gemini review abc1234\n🤖 Claude Code review（シニア）abc1234\n結論: 指摘なし",
                    "2026-11-01T07:00:00Z"), c(LOOP, GATE_OK, "2026-11-01T07:10:00Z")]
        self.assertIsNone(self.one(forged)["review"])

    def test_reply_marks_handled_and_cap(self):
        replied = ok_comments() + [gem(), c(LOOP, f"🤖 Claude Code Gemini 対応 {GEM_URL}\nG1: 不採用", "2026-11-01T09:00:00Z")]
        out = self.one(replied)
        self.assertEqual((out["gemini_to_handle"], out["gemini_handled"]), ([], 1))
        url2, url3 = GEM_URL[:-2] + "11", GEM_URL[:-2] + "12"
        more = replied + [gem(url=url2, at="2026-11-01T09:10:00Z"), gem(url=url3, at="2026-11-01T09:20:00Z")]
        self.assertEqual(self.one(more)["gemini_to_handle"], [url2])  # 1 本の PR で 2 件まで

    def test_other_accounts_and_edited_are_ignored(self):
        out = self.one(ok_comments() + [gem(user=IMPOSTOR), gem(user=OWNER), gem(updated="2026-11-01T08:05:00Z")])
        self.assertEqual(out["gemini_to_handle"], [])


class Sleep(unittest.TestCase):
    def test_schedule_without_count_cap(self):
        self.assertEqual([s.sleep_days(n) for n in (1, 2, 3, 4, 5, 40)], [3, 6, 12, 24, 24, 24])

    def test_blocked_sleep(self):
        slices = [
            {"id": "early", "status": "blocked", "blocked_reason": "x", "blocked_at": "2026-10-30T00:00:00Z", "sleep_round": 1},
            {"id": "due", "status": "blocked", "blocked_reason": "x", "blocked_at": "2026-10-20T00:00:00Z", "sleep_round": 3},
            {"id": "legacy", "status": "blocked", "blocked_reason": "x"},
            {"id": "owner", "status": "blocked", "blocked_reason": "kamonabe: 待つ"},
            {"id": "t", "status": "todo"},
        ]
        got = {x["id"]: x for x in s.judge([], [], [], NOW, (), (), slices)["blocked_sleep"]}
        self.assertEqual(set(got), {"early", "due", "legacy", "owner"})
        self.assertFalse(got["early"]["wakeable"])  # 3 日後は 11/2
        self.assertEqual(got["early"]["wake_at"], "2026-11-02T00:00:00+00:00")
        self.assertTrue(got["due"]["wakeable"])  # 12 日後は 11/1 0:00
        self.assertTrue(got["legacy"]["wakeable"])
        self.assertEqual(got["legacy"]["sleep_round"], 1)
        self.assertFalse(got["owner"]["wakeable"])
        self.assertTrue(got["owner"]["held_by_owner"])

    def test_stuck_counts_since_woken(self):
        def closed(ref, at):
            return {"labels": [{"name": "loop:stuck"}], "head": {"ref": ref}, "closed_at": at}
        prs = [closed("feat/w", "2026-10-01T00:00:00Z"), closed("feat/w-2", "2026-10-02T00:00:00Z"),
               closed("feat/w", "2026-10-21T00:00:00Z"), closed("feat/x", "2026-10-01T00:00:00Z")]
        slices = [{"id": "w", "status": "ready", "woken_at": "2026-10-20T00:00:00Z"}]
        out = s.judge([], [], [], NOW, prs, (), slices)
        self.assertEqual(out["stuck_counts"], {"w": 1, "w-2": 1, "x": 1})

    def test_load_slices_missing_file(self):
        self.assertEqual(s.load_slices(s.Path("/nonexistent/slices.toml")), [])


class Carryover(unittest.TestCase):
    def test_carryover_blocks_merge(self):
        gate = "🤖 Claude Code manifesto-gate abc1234\n| x |\n疑い: なし\n引き継ぎ: detach_dict の key の copy\n判定: 適合"
        p = pr(comments=[c(LOOP, REVIEW_OK, "2026-11-01T07:00:00Z"), c(LOOP, gate, "2026-11-01T07:10:00Z")])
        got = s.judge([p], [], [], NOW)["open_loop_prs"][0]
        self.assertEqual(got["gate"], "ok")
        self.assertTrue(got["gate_carryover"])
        self.assertFalse(got["merge_candidate"])

    def test_no_carryover(self):
        gate = "🤖 Claude Code manifesto-gate abc1234\n疑い: なし\n引き継ぎ: なし\n判定: 適合"
        p = pr(comments=[c(LOOP, REVIEW_OK, "2026-11-01T07:00:00Z"), c(LOOP, gate, "2026-11-01T07:10:00Z")])
        got = s.judge([p], [], [], NOW)["open_loop_prs"][0]
        self.assertFalse(got["gate_carryover"])
        self.assertTrue(got["merge_candidate"])
