import contextlib,hashlib,io,json,os,tempfile,unittest
from pathlib import Path
from unittest.mock import patch
import scheduled_ci_window as w
import state as s
from test_scheduled_ci_window import TARGET,VERSION


class Private(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        home=Path(tmp.name).resolve()
        self.folder=home/".local/share/tsumugi-ci"
        self.folder.mkdir(parents=True,mode=0o700)
        self.file=self.folder/"binding.json"
        self.cfg=dict(nonce="c"*64,pr=1,slot=TARGET,automation="fake-private",
                      device=1,inode=2,rules={name:42 for name in w.NAMES})
        self.result=dict(halt=[],open_loop_prs=[dict(number=1,head_sha=VERSION,
            linked_review=VERSION,wait_from_sha=VERSION,merge_candidate=True)])
        for p in [patch.object(Path,"home",return_value=home),patch.object(s,"LINK_PR",1),
                  patch.object(w,"PRIVATE_PIN",None),patch.object(w,"DEPLOYMENT",None)]:
            p.start()
            self.addCleanup(p.stop)
        self.provision()

    def provision(self):
        raw=json.dumps(self.cfg).encode()
        self.file.write_bytes(raw)
        self.file.chmod(0o600)
        w.PRIVATE_PIN=hashlib.sha256(raw).digest()

    def test_default(self):
        with patch.object(s,"LINK_PR",None),patch.object(w,"PRIVATE_PIN",None),patch.object(os,"open") as op:
            self.assertEqual(w.dispatch([],io.StringIO('{"outside":true}')),"ORIGINAL")
            op.assert_not_called()
            old=dict(open_loop_prs=[dict(number=1,head_sha=VERSION)])
            self.assertEqual(s.public_view(old)["open_loop_prs"][0]["head_sha"],VERSION)

    def test_invalid(self):
        self.assertEqual(w.private_binding()[1],"fake-private")
        for k,v in dict(pr=2,nonce="bad",automation="-fake",slot=0,device=True,rules={}).items():
            with patch.dict(self.cfg,{k:v}):
                self.provision()
                self.deny()
        self.provision()
        self.assertEqual(w.private_binding()[1],"fake-private")
        self.file.chmod(0o644)
        self.deny()
        self.file.chmod(0o600)
        self.file.write_bytes(self.file.read_bytes()+b" ")
        self.deny()
        self.provision()
        self.file.unlink()
        self.deny()

    def test_pipe(self):
        r,t=os.pipe()
        with os.fdopen(r) as source,os.fdopen(t,"w") as dest:
            s.pm_snapshot(self.result,t)
            dest.close()
            with patch.object(w,"refresh",return_value={"outside":True}) as read:
                msg=w.dispatch(["--refresh"],source)
                read.assert_called_once_with("1",VERSION)
                self.assertEqual(w.dispatch([],io.StringIO(msg)),"ORIGINAL")
        self.result["open_loop_prs"][0]["title"]=VERSION
        self.result["open_loop_prs"].append(dict(number=2,head_sha="other"))
        out=json.dumps(s.public_view(self.result))
        self.assertNotIn(VERSION,out)
        self.assertIn("other",out)

    def test_no_target(self):
        self.result["open_loop_prs"][0]["number"]=2
        r,t=os.pipe()
        with os.fdopen(r) as source,os.fdopen(t,"w") as dest:
            s.pm_snapshot(self.result,t)
            dest.close()
            self.assertEqual(source.read(),"")

    def test_failure(self):
        log=io.StringIO()
        with contextlib.redirect_stderr(log),contextlib.redirect_stdout(log):
            with patch.object(w,"refresh",side_effect=ValueError("fake-private")):
                self.assertEqual(w.dispatch(["--refresh"],io.StringIO("1 "+VERSION)),"HOLD")
            with patch("sys.argv",["state"]),patch.object(s,"collect",side_effect=ValueError(VERSION)):
                self.assertEqual(s.main(),2)
        self.assertNotIn(VERSION,log.getvalue())
        self.assertIn("ValueError",json.loads(log.getvalue())["error"])

    def test_regular_file(self):
        with tempfile.TemporaryFile() as f,self.assertRaises(ValueError):
            s.pm_snapshot(self.result,f.fileno())

    def deny(self):
        with self.assertRaises((OSError,ValueError)):
            w.private_binding()

    def test_valid_changed_bytes(self):
        self.assertEqual(w.private_binding()[1],self.cfg["automation"])
        self.file.write_bytes(self.file.read_bytes()+b" ")
        self.deny()

    def test_partial(self):
        with patch.object(s,"LINK_PR",None):
            self.deny()
        with patch.object(w,"PRIVATE_PIN",None):
            self.deny()
        for pin in (False,0,-1,"1"):
            with patch.object(s,"LINK_PR",pin):
                self.deny()

    def test_file_security(self):
        import types
        info=self.file.stat()
        with patch.object(os,"fstat",return_value=types.SimpleNamespace(
                st_uid=info.st_uid+1,st_mode=info.st_mode,st_nlink=1)):
            self.deny()
        with patch.object(os,"fstat",return_value=types.SimpleNamespace(
                st_uid=info.st_uid,st_mode=0o10600,st_nlink=1)):
            self.deny()
        self.file.chmod(0o644)
        self.deny()
        self.file.chmod(0o600)
        other=self.folder/"other"
        os.link(self.file,other)
        self.deny()
        self.file.unlink()
        self.file.symlink_to(other)
        self.deny()

    def test_directory_security(self):
        self.folder.chmod(0o750)
        self.deny()
        self.folder.chmod(0o700)
        with patch.object(os,"getuid",return_value=-1),patch.object(os,"open") as op:
            self.deny()
            op.assert_not_called()
        other=self.folder.with_name("other")
        self.folder.rename(other)
        self.folder.symlink_to(other)
        self.deny()

    def test_limit(self):
        raw=self.file.read_bytes().ljust(8192)
        self.file.write_bytes(raw)
        w.PRIVATE_PIN=hashlib.sha256(raw).digest()
        self.assertEqual(w.private_binding()[0],TARGET)
        self.file.write_bytes(raw+b" ")
        w.PRIVATE_PIN=hashlib.sha256(raw+b" ").digest()
        self.deny()

    def test_no_cli(self):
        with patch.object(w,"dispatch") as dispatch:
            self.assertEqual(w.entry([],io.StringIO()),"HOLD")
            dispatch.assert_not_called()
        with patch.object(s,"LINK_PR",None),patch.object(w,"PRIVATE_PIN",None):
            with patch.object(os,"fstat",return_value=self.file.stat()):
                self.assertEqual(w.entry(["--refresh"],io.StringIO()),"HOLD")
            self.assertEqual(w.dispatch(["extra"],io.StringIO('{"outside":true}')),"HOLD")

    def test_no_fd_on_stop(self):
        for halt,ok in [([1],True),([],False),([],1)]:
            self.result["halt"]=halt
            self.result["open_loop_prs"][0]["merge_candidate"]=ok
            r,t=os.pipe()
            with os.fdopen(r) as source,os.fdopen(t,"w") as dest:
                s.pm_snapshot(self.result,t)
                dest.close()
                self.assertEqual(source.read(),"")

    def test_main_output(self):
        out=io.StringIO()
        with contextlib.redirect_stdout(out),patch("sys.argv",["state"]),patch.object(
                s,"collect",return_value=([],[],[],[])),patch.object(s,"collect_gate_doubts",
                return_value=[]),patch.object(s,"load_slices",return_value=[]),patch.object(
                s,"judge",return_value=self.result):
            self.assertEqual(s.main(),0)
        self.assertNotIn(VERSION,out.getvalue())

    def test_schema(self):
        for key,value in [("pr",True),("device",0),("inode",True),("automation","bad/path"),
                          ("rules",{n:True for n in w.NAMES}),("extra",0)]:
            with patch.dict(self.cfg,{key:value}):
                self.provision()
                self.deny()

    def test_nonpositive(self):
        with patch.object(s,"LINK_PR",0),patch.dict(self.cfg,pr=0):
            self.provision()
            self.deny()
        self.cfg["rules"]={n:0 for n in w.NAMES}
        self.provision()
        self.deny()

    def test_duplicate_key_only(self):
        self.assertEqual(w.private_binding()[1],"fake-private")
        raw=b'{"pr":1,'+self.file.read_bytes()[1:]
        self.file.write_bytes(raw)
        w.PRIVATE_PIN=hashlib.sha256(raw).digest()
        self.deny()

    def test_fd_isolated(self):
        import copy
        self.result["open_loop_prs"].append(dict(number=2,head_sha="other",merge_candidate=True))
        def invoke(args,err):
            output=io.StringIO()
            with contextlib.redirect_stdout(output),patch("sys.argv",["state","--pm-pipe",*args]),patch.object(
                    s,"collect",return_value=([],[],[],[])),patch.object(s,"collect_gate_doubts",
                    return_value=[]),patch.object(s,"load_slices",return_value=[]),patch.object(
                    s,"judge",return_value=copy.deepcopy(self.result)),patch.object(
                    s,"pm_snapshot",side_effect=err) as send:
                self.assertEqual(s.main(),0)
                self.assertNotIn(VERSION,output.getvalue())
                data=json.loads(output.getvalue())
                data.pop("checked_at")
                return data,send.call_count
        good,count=invoke([],None)
        self.assertEqual(count,1)
        self.assertEqual(good["open_loop_prs"][1],self.result["open_loop_prs"][1])
        self.assertEqual(invoke([],BrokenPipeError(VERSION)),(good,1))
        self.assertEqual(invoke(["--repo","other"],None),(good,0))
        self.assertEqual(invoke(["--now","2001-01-01T00:00:00Z"],None),(good,0))

    def test_unrelated_error(self):
        out=io.StringIO()
        with contextlib.redirect_stdout(out),patch("sys.argv",["state"]),patch.object(
                s,"collect",side_effect=ValueError("unrelated")):
            self.assertEqual(s.main(),2)
        self.assertEqual(json.loads(out.getvalue())["error"],repr(ValueError("unrelated")))

    def test_main_entry_guard(self):
        """Exercise the real __main__ in an isolated interpreter, including E02."""
        import subprocess
        import sys
        home = self.folder.parents[2]
        script = home / "scheduled_ci_window.py"
        source = Path(w.__file__).read_text()
        self.assertEqual(source.count("PRIVATE_PIN = None"), 1)
        driver = """
import runpy, sys
def deny(event, args):
    if event in ('subprocess.Popen', 'os.system', 'os.posix_spawn', 'socket.connect'):
        raise RuntimeError('external I/O forbidden')
sys.addaudithook(deny)
sys.path.insert(0, sys.argv[1])
import state
state.LINK_PR = 1 if sys.argv[2] == 'on' else None
sys.argv = ['scheduled_ci_window.py']
runpy.run_path(sys.argv[0], run_name='__main__')
"""
        for selected, pinned, expected in [
                (False, False, "ORIGINAL"), (True, False, "HOLD"),
                (False, True, "HOLD"), (True, True, "HOLD")]:
            with self.subTest(selected=selected, pinned=pinned):
                pin = w.PRIVATE_PIN if pinned else None
                script.write_text(source.replace("PRIVATE_PIN = None",
                                                 "PRIVATE_PIN = " + repr(pin)))
                result = subprocess.run(
                    [sys.executable, "-I", "-B", "-S", "-c", driver,
                     str(Path(w.__file__).resolve().parent), "on" if selected else "off"],
                    cwd=home, env={"HOME": str(home), "PATH": ""},
                    input='{"outside":true}', text=True, capture_output=True, timeout=10)
                self.assertEqual(result.returncode, 0)
                self.assertEqual(result.stderr, "")
                self.assertEqual(result.stdout, expected + "\n")
