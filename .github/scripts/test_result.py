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
def runtime():
    return dict(GITHUB_EVENT_NAME="pull_request_target",GITHUB_REPOSITORY=REPO,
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
                read.side_effect=[io.BytesIO(b'{"changed_files":0}'),io.BytesIO(b'[]')]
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
        for key in runtime():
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
