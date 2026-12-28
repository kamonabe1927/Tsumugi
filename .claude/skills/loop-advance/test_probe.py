"""Offline regression tests. Run with python3 -B -m unittest discover -s .claude/skills/loop-advance."""
import hashlib
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import probe


class ProbeTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name)
        self.root = self.home / ".local/share/tsumugi-phase2c"
        self.lib = self.home / ".local/lib/tsumugi-phase2c"
        python = self.home / ".local/bin/python3.14"
        python.parent.mkdir(parents=True)
        python.symlink_to(sys.executable)
        self.cfg = self.root / "probe.once"
        self.ticket = self.root / "allow-2000010100"
        for directory in (self.root, self.lib, self.ticket):
            directory.mkdir(parents=True, mode=0o700)
        self.cfg.write_text("{}")
        self.cfg.chmod(0o600)

    def test_gate_failure_leaves_config(self):
        with patch.object(probe, "LOCAL", self.root), patch.object(probe, "gate", return_value=False):
            self.assertEqual(probe.probe(), 1)
        self.assertTrue(self.cfg.exists())

    def test_bad_config_consumed_after_gate(self):
        with patch.object(probe, "LOCAL", self.root), patch.object(probe, "gate", return_value=True):
            with self.assertRaises(KeyError):
                probe.probe()
        self.assertFalse(self.cfg.exists())

    def test_placement(self):
        text = Path(__file__).with_name("SKILL.md").read_text()
        self.assertLess(text.index("gh api user"), text.index("scripts/state.py"))
        self.assertLess(text.index("halt"), text.index("pm_terminal_probe()"))
        self.assertLess(text.index("pm_terminal_probe()"), text.index("4. 読む"))

    def shell(self):
        text = Path(__file__).with_name("SKILL.md").read_text()
        block = text.split("一時的な端末確認", 1)[1].split("```sh")[1].split("```")[0]
        block = block.replace("TZ=Asia/Tokyo /bin/date +%Y%m%d%H", "printf 2000010100")
        if sys.platform != "darwin":
            block = block.replace("stat -f '%u:%Lp'", "stat -c '%u:%a'")
        result = subprocess.run(["/bin/sh", "-ec", block + "\necho continued"],
                                env={"HOME": str(self.home), "PATH": os.environ["PATH"]},
                                capture_output=True, text=True, check=True)
        self.assertEqual(result.stderr, "")
        return result.stdout.splitlines()

    def fixture(self, status, valid=True):
        # Only inert test data in a temporary home, never a production approval.
        code = f"raise SystemExit({status})".encode()
        for name, data in [("probe.py", code), ("approved.sha256",
                           hashlib.sha256(code if valid else b"other").hexdigest().encode())]:
            path = self.lib / name
            path.write_bytes(data)
            path.chmod(0o400)

    def test_success_once(self):
        self.fixture(20)
        self.assertEqual(self.shell(), ["20", "continued"])
        self.assertEqual(self.shell(), ["continued"])

    def test_failure_never_retries_with_leftover_config(self):
        self.fixture(1)
        self.assertEqual(self.shell(), ["1", "continued"])
        self.assertTrue(self.cfg.exists())
        self.assertEqual(self.shell(), ["continued"])

    def test_wrong_approval(self):
        self.fixture(20, False)
        self.assertEqual(self.shell(), ["continued"])
        self.assertFalse(self.ticket.exists())

    def test_unarmed_and_expired(self):
        self.assertEqual(self.shell(), ["continued"])
        self.fixture(20)
        self.ticket.rename(self.root / "allow-1999123120")
        self.assertEqual(self.shell(), ["continued"])

    def test_unsafe_permissions(self):
        self.fixture(20)
        self.cfg.chmod(0o644)
        self.assertEqual(self.shell(), ["continued"])
