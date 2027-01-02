import contextlib
import io
import json
import os
import subprocess
import sys
import unittest
from email.message import Message
from unittest.mock import patch
import frozen_guard as g

MARK="FROZEN_STATUS_ID="
LEAK="private-marker\n"+MARK+"888"
HEAD="a"*40
BASE="b"*40
REPO="kamonabe1927/Tsumugi"
REF="refs/heads/main"
RULES=os.path.join(os.path.dirname(os.path.abspath(__file__)),"..","frozen-paths.txt")
def runtime():
    return dict(FROZEN_FILE=RULES,GITHUB_EVENT_NAME="pull_request_target",GITHUB_REPOSITORY=REPO,
                GITHUB_REF=REF,GITHUB_SHA=BASE,GITHUB_WORKFLOW_SHA=BASE,
                GITHUB_WORKFLOW_REF=REPO+"/.github/workflows/frozen-guard.yml@"+REF)



class Result(unittest.TestCase):
    def invoke(self, mutate=lambda x:None, code=201, loss=None, bad_url=False,
               raw=None, fail=False, bad_message=False, short=False, alter=None, change=None, noise=False):
        calls=[]
        env={"GITHUB_TOKEN":LEAK.splitlines()[0],"REPO":REPO,
             "PR_NUMBER":"2","HEAD_SHA":HEAD}
        env.update(runtime())
        if alter:
            alter(env)
        refs=[]
        def send(req,timeout):
            if req.method == "GET" and req.full_url.endswith("/pulls/2"):
                pr=dict(number=2,state="open",changed_files=0,labels=[],head=dict(sha=HEAD),
                        base=dict(ref="main",repo=dict(full_name=REPO)))
                result=io.BytesIO(json.dumps(pr).encode())
                result.status=200
                result.geturl=lambda: req.full_url
                return result
            if req.method == "GET":
                refs.append(req)
                data=dict(ref=REF,object=dict(type="commit",sha=BASE))
                if change:
                    change(data,len(refs))
                result=io.BytesIO(json.dumps(data).encode())
                result.status=200
                result.geturl=lambda: req.full_url
                return result
            if noise:
                print(LEAK)
                print(LEAK,file=g.sys.stderr)
            calls.append(req)
            if loss=="open":
                raise TimeoutError(LEAK)
            row=dict(json.loads(req.data),id=42,url=req.full_url,target_url=None)
            mutate(row)
            data=json.dumps(row).encode()
            if raw:
                data=raw(data)
            r=io.BytesIO(data)
            r.status=code
            r.headers=Message()
            r.headers["Content-Length"]=str(len(data)+int(short))
            r.geturl=lambda: req.full_url+("/other" if bad_url else "")
            if loss=="read":
                r.read=lambda n: (_ for _ in ()).throw(ConnectionResetError(LEAK))
            return r
        out,err=io.StringIO(),io.StringIO()
        with patch.dict(os.environ,env,clear=True),patch.object(g.urllib.request,"urlopen") as read, \
             patch.object(g.urllib.request,"build_opener") as opener, \
             patch.object(g,"decide",return_value=(not fail,LEAK if bad_message else "safe")), \
             contextlib.redirect_stdout(out),contextlib.redirect_stderr(err):
            if loss=="get":
                read.side_effect=OSError(LEAK)
            else:
                read.side_effect=[io.BytesIO(b'[]')]
            opener.return_value.open.side_effect=send
            rc=g.main()
        self.assertNotIn(BASE,out.getvalue()+err.getvalue())
        for ref in refs:
            self.assertEqual(ref.full_url,"https://api.github.com/repos/"+REPO+"/git/ref/heads/main")
        if alter or change:
            self.assertEqual(len(calls),0)
            self.assertLessEqual(read.call_count,2)
            return rc,out.getvalue(),err.getvalue()
        self.assertEqual(len(refs),2)
        self.assertEqual(len(calls),1)
        self.assertEqual(calls[0].method,"POST")
        self.assertIsInstance(opener.call_args.args[0],g.NoRedirect)
        self.assertIsNone(opener.call_args.args[0].redirect_request())
        self.assertNotIn("private-marker",out.getvalue()+err.getvalue())
        self.assertNotIn(HEAD,out.getvalue()+err.getvalue())
        self.assertNotIn("private-marker",calls[0].data.decode())
        return rc,out.getvalue(),err.getvalue()

    def reject(self,**kw):
        rc,out,err=self.invoke(**kw)
        self.assertEqual(rc,1)
        self.assertEqual(out,"")
        self.assertIn(err,("", "commit status の発行結果を確認できませんでした\n"))

    def test_positive_and_negative_decisions(self):
        for fail in (False,True):
            self.assertEqual(self.invoke(fail=fail),(int(fail),MARK+"42\n",""))

    def test_id(self):
        for item in (0,-1,True,False,1.0,"42","01","1\n",None,[],{}):
            with self.subTest(value_type=type(item).__name__):
                self.reject(mutate=lambda x:x.update(id=item))
        self.reject(mutate=lambda x:x.pop("id"))

    def test_response(self):
        for key in ("url","target_url","state","description","context"):
            self.reject(mutate=lambda x:x.pop(key))
            self.reject(mutate=lambda x:x.update({key:"wrong"}))
        self.reject(mutate=lambda x:x.update(sha="other"))
        self.reject(bad_url=True)
        for code in (200,202,301,307,400,500,"201"):
            self.reject(code=code)

    def test_injection(self):
        for text in (LEAK,MARK+"12","\r","\n","\u2028","\x1b"):
            self.reject(mutate=lambda x:x.update(extra=[{"field":text}]))
            self.reject(mutate=lambda x:x.update({text:1}))
        self.reject(bad_message=True)

    def test_json(self):
        for bad in (b"{}",b"[]",b"",b"\xff",b"null",b"1",b'{"id":true}'):
            self.reject(raw=lambda _:bad)
        for extra in (b'"id":42',b'"i\\u0064":43',b'"obj":{"a":1,"a":1}',b'"bad":NaN'):
            self.reject(raw=lambda d:d[:-1]+b","+extra+b"}")
        self.reject(raw=lambda d:d+b"\nFROZEN_STATUS_ID=999")
        self.reject(raw=lambda d:d+b" "*65536)

    def test_lost(self):
        for loss in ("open","read","get"):
            self.reject(loss=loss)
        self.reject(short=True)

    def test_base_variables(self):
        for key in runtime().keys()-{"FROZEN_FILE"}:
            with self.subTest(key=key):
                self.reject(alter=lambda env: env.pop(key))
                self.reject(alter=lambda env: env.update({key:LEAK}))
        for value in ("", "0"*40, BASE.upper(), BASE+"\n", BASE[:7], HEAD):
            self.reject(alter=lambda env:env.update(GITHUB_WORKFLOW_SHA=value,GITHUB_SHA=value))
        self.reject(alter=lambda env:env.update(GITHUB_EVENT_NAME="pull_request"))

    def test_independent_ref(self):
        self.reject(change=lambda data,n:data["object"].update(sha=HEAD))
        for value in (None,True,"",HEAD,LEAK,BASE+"\n"):
            self.reject(change=lambda data,n: data["object"].update(sha=value) if n==2 else None)
        self.reject(change=lambda data,n:data.pop("object") if n==2 else None)
        self.reject(change=lambda data,n:data.update(ref="refs/heads/other") if n==2 else None)
        self.reject(change=lambda data,n:data["object"].update(type="tag") if n==2 else None)

    def test_ref_loss_and_noise(self):
        def lost(data,n):
            if n==2:
                print(LEAK)
                print(LEAK,file=g.sys.stderr)
                raise TimeoutError(LEAK)
        self.reject(change=lost)
        self.assertEqual(self.invoke(noise=True),(0,MARK+"42\n",""))

    def test_direct_writes(self):
        script = """
import os, sys, frozen_guard as g
def noisy():
    for fd in (1,2):
        os.write(fd,b'private-marker\\nFROZEN_STATUS_ID=888\\n')
    if sys.argv[1]=='fail':
        raise ValueError('private-marker')
    return 0,42
g.evaluate=noisy
sys.exit(g.main())
"""
        for mode in ("fail","pass"):
            run=subprocess.run([sys.executable,"-B","-c",script,mode],
                               cwd=os.path.dirname(g.__file__),capture_output=True,timeout=10)
            self.assertEqual(run.returncode,int(mode=="fail"))
            self.assertEqual(run.stdout,b"" if mode=="fail" else b"FROZEN_STATUS_ID=42\n")
            self.assertNotIn(b"private-marker",run.stderr)
            self.assertNotIn(b"FROZEN_STATUS_ID",run.stderr)

    def test_saved_pipe_references(self):
        script = """
import sys, frozen_guard as g
out, err = sys.stdout, sys.stderr
def noisy():
    out.write('FROZEN_STATUS_ID=888\\n')
    out.buffer.write(b'private-marker\\n')
    err.write('private-marker')
    sys.__stdout__.write('private-marker')
    if sys.argv[1]=='fail':
        raise TimeoutError('private-marker')
    return 0,42
g.evaluate=noisy
sys.exit(g.main())
"""
        for mode in ("fail","pass"):
            run=subprocess.run([sys.executable,"-B","-c",script,mode],
                               cwd=os.path.dirname(g.__file__),capture_output=True,timeout=10)
            self.assertEqual(run.returncode,int(mode=="fail"))
            self.assertEqual(run.stdout,b"" if mode=="fail" else b"FROZEN_STATUS_ID=42\n")
            self.assertNotIn(b"private-marker",run.stderr)
            self.assertNotIn(b"FROZEN_STATUS_ID",run.stderr)


class Denial(unittest.TestCase):
    def simulate(self, case):
        import tempfile
        new="c"*40
        posts=[]
        phases=[]
        timeline=[]
        def call(api, method, path, body=None, *, strict=False):
            if method=="POST":
                if case=="late":
                    timeline.append("newer_success")
                timeline.append(body["state"])
                posts.append((path,body["state"],body["context"]))
                if case=="lost":
                    raise TimeoutError(LEAK)
                return 42
            if path=="/git/ref/heads/main":
                phases.append("lookup")
                value=BASE if len(phases)==1 or case=="stable" else new
                if case=="initial":
                    value=new
                if case=="again" and len(phases)==3:
                    value="d"*40
                if (case=="unavailable" and len(phases)==2) or (case=="first503" and len(phases)==1):
                    raise g.urllib.error.HTTPError("mock",503,"fixture",{},None)
                return dict(ref=REF,object=dict(type="commit",sha=value))
            if path=="/pulls/2":
                if strict and case=="missing_pr":
                    raise TimeoutError(LEAK)
                return dict(changed_files=1,number=2,state="open",
                            head=dict(sha=new if case=="head" else HEAD),
                            labels=[dict(name="frozen-ok")] if strict and case=="restored" else [],
                            base=dict(ref="main",sha=BASE if case=="lag" else new,repo=dict(full_name=REPO)))
            if "check-suites" in path:
                return dict(check_suites=[dict(created_at="2027-01-01T00:00:00Z")])
            raise ValueError
        def pages(api,path):
            if case=="unknown":
                raise TimeoutError(LEAK)
            return [dict(filename="README.md" if case=="allow" else ".github/scripts/frozen_guard.py")] if path.endswith("/files") else []
        out,err=io.StringIO(),io.StringIO()
        with tempfile.NamedTemporaryFile("w") as payload:
            json.dump(dict(action="unlabeled",number=2,repository=dict(full_name=REPO),
                           pull_request=dict(head=dict(sha=HEAD),base=dict(sha=HEAD if case=="wrong_base" else BASE,ref="main",repo=dict(full_name=REPO))),
                           label=dict(name="other" if case=="other" else "frozen-ok")),payload)
            payload.flush()
            env=dict(runtime(),GITHUB_EVENT_PATH=payload.name,EVENT_ACTION="unlabeled",PR_NUMBER="2",
                     GITHUB_TOKEN="dummy",REPO=REPO,HEAD_SHA=HEAD)
            with patch.dict(os.environ,env,clear=True),patch.object(g.GitHub,"call",call),patch.object(g.GitHub,"pages",pages),contextlib.redirect_stdout(out),contextlib.redirect_stderr(err):
                self.assertEqual(g.main(),1)
        self.assertNotIn(MARK,err.getvalue())
        self.assertNotIn("private-marker",err.getvalue()+out.getvalue())
        self.assertEqual(out.getvalue(),MARK+"42\n" if case=="stable" else "")
        self.assertTrue(all(x==("/statuses/"+HEAD,"failure",g.STATUS_CONTEXT) for x in posts))
        if case=="late":
            self.assertEqual(timeline,["newer_success","failure"])
        return len(posts),len(phases)

    def test_denial(self):
        self.assertEqual(self.simulate("stable"),(1,2))
        for case in ("initial","first503"):
            self.assertEqual(self.simulate(case),(1,1))
        for case in ("merge","lag","unavailable","unknown","allow","other"):
            with self.subTest(case=case):
                self.assertEqual(self.simulate(case),(1,2))

    def test_uncertain_response(self):
        self.assertEqual(self.simulate("lost"),(1,2))

    def test_late_overwrite_limit(self):
        self.assertEqual(self.simulate("late"),(1,2))
        self.assertEqual(self.simulate("restored")[0],0)

    def test_reject(self):
        for case in ("head","restored","wrong_base","missing_pr"):
            with self.subTest(case=case):
                self.assertEqual(self.simulate(case)[0],0)


class Recovery(unittest.TestCase):
    def simulate(self, case):
        import tempfile

        sync=case.startswith('sync')
        action='synchronize' if sync else 'unlabeled'
        old='c'*40
        age=old if case.startswith('old') else BASE
        event=dict(action=action,number=2,repository=dict(full_name=REPO),label=dict(name='frozen-ok'),
            pull_request=dict(labels=[] if case=='sync_absent' else [dict(name='frozen-ok')],head=dict(sha=HEAD),base=dict(sha=age,ref='main',repo=dict(full_name=REPO))))
        writes=[]
        labels=[dict(name='frozen-ok')] if sync or case=='restored' else []
        row=dict(number=2,head=dict(sha=old if case=='wrong' else HEAD),state='open',labels=labels,base=event['pull_request']['base'])
        def fail():
            raise g.urllib.error.HTTPError('mock',503,'x',{},None)
        def call(api,method,path,body=None,*,strict=False):
            if method=='POST':
                self.assertEqual(path, '/statuses/'+HEAD)
                writes.append(body['state'])
                if case=='lost': raise TimeoutError
                return 2
            if method=='DELETE':
                self.assertEqual(path, '/issues/2/labels/frozen-ok')
                writes.append('delete')
                if case=='sync_loss': raise TimeoutError
                if case!='sync_readded': labels.clear()
                return []
            if path=='/git/ref/heads/main':
                if case=='old503': fail()
                return dict(ref=REF,object=dict(type='commit',sha=BASE if case in ('pr503','both') else old))
            if path.startswith('/compare/'):
                return dict(status='diverged' if case=='old_bad' else 'ahead',base_commit=dict(sha=old),merge_base_commit=dict(sha=old))
            if path=='/pulls/2':
                if case in ('pr503','both','pr_move'): fail()
                return row
            if path.startswith('/pulls?'):
                if case=='both': fail()
                return [row]
            if 'check-suites' in path:
                return dict(total_count=1,check_suites=[dict(created_at='2027-01-02T00:00:00Z')])
            if '/events?' in path:
                call.n+=1
                if case=='sync_missing':return []
                date='03' if case=='sync_new' or case=='sync_race' and call.n>1 else '01'
                return [dict(event='labeled',actor=dict(id=0 if case=='sync_actor' else g.OWNER_ID),label=dict(name='frozen-ok'),created_at='2027-01-'+date+'T00:00:00Z')]
            raise AssertionError
        call.n=0
        with tempfile.NamedTemporaryFile('w') as f:
            json.dump(event,f);f.flush()
            env=dict(runtime(),GITHUB_EVENT_PATH=f.name,EVENT_ACTION=action,PR_NUMBER='2',GITHUB_TOKEN='dummy',REPO=REPO,HEAD_SHA=HEAD)
            if case=='source':env['GITHUB_SHA']=old
            out,err=io.StringIO(),io.StringIO()
            with patch.dict(os.environ,env,clear=True),patch.object(g.GitHub,'call',call),patch.object(g.GitHub,'pages',side_effect=AssertionError),contextlib.redirect_stdout(out),contextlib.redirect_stderr(err):
                self.assertEqual(g.main(), 1)
            self.assertEqual(out.getvalue(), '')
            self.assertNotIn(MARK, err.getvalue())
        return ','.join(writes) or '-'

    def test_recovery(self):
        cases = {
            "failure": ("old_move", "old503", "pr503", "pr_move", "lost"),
            "delete,failure": ("sync_old",),
            "delete": ("sync_loss", "sync_readded"),
            "-": ("both", "old_bad", "wrong", "restored", "source", "sync_race",
                  "sync_new", "sync_missing", "sync_absent", "sync_actor"),
        }
        for expected, names in cases.items():
            for name in names:
                with self.subTest(case=name):
                    self.assertEqual(self.simulate(name), expected)
