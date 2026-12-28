import unittest
from unittest.mock import patch
import state as s

class Links(unittest.TestCase):
    def setUp(self):
        self.v = "a"*40
        self.rows = []
        self.pr = dict(number=1,head=dict(sha=self.v),comments=self.rows)
        for role,ok in [(s.REVIEW_HEAD,s.REVIEW_OK),(s.GATE_HEAD+" ",s.GATE_OK)]:
            self.rows.append(dict(user=dict(id=s.LOOP_ID),
                issue_url=f"https://api.github.com/repos/{s.LINK_REPO}/issues/1",
                created_at="2001-01-01T00:00:00Z",updated_at="2001-01-01T00:00:00Z",
                body=f"{role}{self.v[:7]}\nhttps://github.com/{s.LINK_REPO}/commit/{self.v}\n{ok}"))

    def proof(self):
        with patch.object(s,"LINK_PR",1):
            return s.linked_review(s.LINK_REPO,self.pr)["linked_review"]

    def test_success(self):
        self.assertEqual(self.proof(),self.v)
        for row in self.rows:
            row["body"] = row["body"].splitlines()[0]+"\n"+row["body"].splitlines()[-1]
        self.assertEqual(s.verdict(s.writes(self.pr),self.v,s.REVIEW_HEAD,s.REVIEW_OK),"ok")
        self.assertIsNone(self.proof())

    def test_scope(self):
        self.assertEqual(s.linked_review(s.LINK_REPO,self.pr),{})
        with patch.object(s,"LINK_PR",2):
            self.assertEqual(s.linked_review(s.LINK_REPO,self.pr),{})
        with patch.object(s,"LINK_PR",1):
            self.assertEqual(s.linked_review("other",self.pr),{})

    def test_fields(self):
        for row in self.rows:
            body=row["body"]
            for change in [dict(user=dict(id=0)),dict(updated_at="2002-01-01T00:00:00Z"),
                           dict(issue_url="other"),dict(body=body.replace(s.LINK_REPO,"other")),
                           dict(body=body.replace(self.v,self.v[:7]+"b"*33)),
                           dict(body=body+"\nother"), dict(body=body.replace("\n","\nextra\n",1)),
                           dict(body=body.replace("\n","\n"+body.splitlines()[1]+"\n",1))]:
                with patch.dict(row,change):
                    self.assertIsNone(self.proof())
            self.rows.append(row)
            self.assertIsNone(self.proof())
            self.rows.pop()

    def test_changed(self):
        self.pr["head"]["sha"]="b"*40
        self.assertIsNone(self.proof())

    def test_missing(self):
        self.rows.pop()
        self.assertIsNone(self.proof())

    def test_handoff(self):
        import scheduled_ci_window as w
        with patch.object(s,"LINK_PR",1), patch.object(w,"DEPLOYMENT",(1,None,None,())), patch.object(w,"trial") as call:
            self.assertEqual(w.synchronous(["2","design",self.v,self.v]),w.ci.Decision.ORIGINAL)
            call.assert_not_called()
            w.synchronous(["1","design",self.v,self.proof()])
            self.assertEqual(call.call_args.args[-1],self.v)

    def test_both_old_same_prefix(self):
        self.pr["head"]["sha"] = self.v[:7]+"b"*33
        self.assertIsNone(self.proof())

    def test_owner_not_role(self):
        for row in self.rows:
            with patch.dict(row, user=dict(id=s.OWNER_ID)):
                self.assertIsNone(self.proof())

    def test_partial_deployment(self):
        import scheduled_ci_window as w
        with patch.object(w,"DEPLOYMENT",(1,None,None,())), patch.object(w,"trial") as call:
            self.assertEqual(w.synchronous(["1","design",self.v,self.v]),w.ci.Decision.HOLD)
            with patch.object(s,"LINK_PR",1):
                for fields in ([],["x"],["1"],["1","design",self.v],["1"]*5):
                    self.assertEqual(w.synchronous(fields),w.ci.Decision.HOLD)
            call.assert_not_called()

    def test_opus(self):
        row = self.rows[1]
        row["body"] = row["body"].replace("\n","（代替: Opus）\n",1)
        self.assertEqual(self.proof(),self.v)

    def test_doubt_in_body(self):
        row = self.rows[1]
        row["body"] = row["body"].replace(s.GATE_OK,s.GATE_NG+"\n"+s.GATE_OK)
        self.assertIsNone(self.proof())

    def test_collect_to_entry(self):
        import scheduled_ci_window as w
        now = s.parse_time("2001-01-02T00:00:00Z")
        def fake(url, **kwargs):
            if "/pulls?state=open" in url:
                return [dict(number=n,labels=[dict(name=next(iter(s.LOOP_LABELS)))],
                             head=dict(sha=self.v)) for n in [1,2]]
            return self.rows if "/issues/1/comments" in url else []
        for pin in (None,1):
            with patch.object(s,"LINK_PR",pin), patch.object(s,"gh",side_effect=fake), patch.object(s,"pushed_time",return_value=None):
                prs,issues,merged,closed=s.collect(s.LINK_REPO,now)
                data=s.judge(prs,issues,merged,now,closed)
                a,b=data["open_loop_prs"]
                self.assertNotIn("linked_review",b)
                if pin is None:
                    self.assertNotIn("linked_review",a)
                    continue
                self.assertEqual(a["linked_review"],self.v)
                a.update(merge_candidate=True, merge_kind="design")
                with patch.object(w,"synchronous") as call:
                    w.from_state(data)
                    call.assert_called_once_with(["1","design",self.v,self.v])
                    a.pop("linked_review")
                    self.assertEqual(w.from_state(data),w.ci.Decision.HOLD)
                    call.assert_called_once()

    def test_veto(self):
        import scheduled_ci_window as w
        row=dict(number=1,merge_kind="design",merge_candidate=True,head_sha=self.v,linked_review=self.v)
        with patch.object(s,"LINK_PR",1), patch.object(w,"synchronous") as call:
            for halt,candidate in [([1],True),([],False),([],1)]:
                row["merge_candidate"]=candidate
                self.assertEqual(w.from_state(dict(halt=halt,open_loop_prs=[row])),w.ci.Decision.HOLD)
            call.assert_not_called()

    def test_json_cli(self):
        import subprocess, sys, scheduled_ci_window as w
        for raw,expected in [('{"outside":true}',"ORIGINAL"),('{"outside":1}',"HOLD"),('{"outside":1.0}',"HOLD"),
                             ('{"outside":false,"outside":true}',"HOLD"),
                             ('{}',"HOLD"),("1 design x y","HOLD"),("","HOLD")]:
            proc=subprocess.run([sys.executable,"-B",w.__file__],input=raw,text=True,
                                capture_output=True,check=True)
            self.assertEqual(proc.stdout.strip(),expected)

    def test_target_collect(self):
        self.pr.update(state="open", draft=False,base={"ref":"main"},labels=[dict(name="loop:design")])
        paths=[]
        def fake(url, **kwargs):
            paths.append(url)
            if url.endswith("/pulls/1"):
                return self.pr
            return self.rows if "/issues/1/comments" in url else []
        with patch.object(s,"LINK_PR",1),patch.object(s,"gh",side_effect=fake),patch.object(s,"pushed_time",return_value=None):
            prs,*rest=s.collect(s.LINK_REPO,None,only=1)
        self.assertEqual(prs[0]["linked_review"],self.v)
        self.assertTrue(all("/pulls/1" in u or "/issues/1/" in u for u in paths))
        self.assertEqual(len(paths),len(set(paths)))

    def test_fresh_to_stdin(self):
        import scheduled_ci_window as w
        import test_scheduled_ci_window as base
        import json, tempfile
        from pathlib import Path
        self.pr.update(state="open",draft=False,base={"ref":"main"},labels=[dict(name="loop:design")])
        def fake(url, **kwargs):
            if url.endswith("/pulls/1"):
                return self.pr
            if "/check-suites?" in url:
                return dict(check_suites=[dict(created_at="2001-01-01T00:00:00Z")])
            return self.rows if "/issues/1/comments" in url else []
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp).resolve()/"ledger"
            path.touch(mode=0o600)
            ledger=w.Ledger(path,path.stat().st_dev,path.stat().st_ino)
            with patch.object(w,"DEPLOYMENT",(base.TARGET,"mock",ledger,())), patch.object(
                    s,"LINK_PR",1), patch.object(s,"gh",side_effect=fake), patch(
                    "time.time_ns",return_value=base.TARGET*1000000), patch.object(w,"synchronous") as call:
                w.receive(json.loads(json.dumps(w.refresh("1",self.v))))
                call.assert_called_once_with(["1","design",self.v,self.v])

    def test_target_constraints(self):
        self.pr.update(state="open",draft=False,base={"ref":"main"},labels=[])
        for change in (dict(number=2),dict(state="closed"),dict(draft=True),dict(base={"ref":"dev"})):
            with self.subTest(change=change),patch.dict(self.pr,change),patch.object(
                    s,"gh",return_value=self.pr) as read,self.assertRaises(ValueError):
                s.collect(s.LINK_REPO,None,only=1)
            read.assert_called_once()

    def test_latest_push_and_scope(self):
        self.pr.update(state="open",draft=False,base={"ref":"main"},labels=[dict(name="loop:design")])
        prefix="repos/"+s.LINK_REPO
        parent="b"*40
        expected={"/pulls/1":self.pr, "/issues/1/comments?per_page=100":self.rows,
                  "/pulls/1/reviews?per_page=100":[], "/pulls/1/comments?per_page=100":[],
                  "/pulls/1/commits?per_page=100":[dict(sha=parent),
                     dict(sha=self.v,parents=[dict(sha=parent),dict(sha="c"*40)])],
                  "/commits/"+self.v+"/check-suites?per_page=100":
                     dict(check_suites=[dict(created_at="2001-01-01T00:00:00Z")])}
        def read(path,**kw):
            self.assertTrue(path.startswith(prefix))
            return expected.pop(path[len(prefix):])
        with patch.object(s,"gh",side_effect=read),patch.object(s,"LINK_PR",1):
            prs,*rest=s.collect(s.LINK_REPO,None,only=1)
            self.assertFalse(expected)
            for instant,eligible in [("01:29:59",False),("01:30:00",True)]:
                now=s.parse_time("2001-01-01T"+instant+"Z")
                row=s.judge(prs,[],[],now)["open_loop_prs"][0]
                self.assertEqual(row["wait_from_sha"],self.v)
                self.assertIs(row["merge_candidate"],eligible)
