import unittest
from unittest.mock import patch
import test_scheduled_ci_window as base
from scheduled_ci_window import trial, NAMES
from one_round_ci import Decision as D


class Connection(unittest.TestCase):
    reply = base.TestWindow.reply

    def setUp(self):
        base.TestWindow.setUp(self)
        self.rules = [(name, 42) for name in NAMES]
        self.jobs = [dict(id=i, name=n, app=dict(id=42), head_sha=base.VERSION,
                          status="completed", conclusion="success")
                     for i, n in enumerate(NAMES, 1)]
        self.get.side_effect = [dict(total_count=7, check_runs=self.jobs),
                                dict(sha=base.VERSION, total_count=1, state="success",
                                     statuses=[dict(context="Frozen guard (status)", state="success")])]

    def call(self, delta=70000, reviewed=base.VERSION):
        with patch("time.time_ns", return_value=(base.TARGET+delta)*1000000):
            return trial(base.TARGET, "mock", self.ledger, self.rules,
                         "design", base.VERSION, reviewed)

    def test_once(self):
        self.assertEqual(self.call(), D.GREEN)
        self.assertEqual(self.call(), D.HOLD)
        self.assertEqual(self.get.call_count, 2)
        self.test_outside()

    def test_outside(self):
        self.process.reset_mock()
        self.ledger = None
        for delta in (-1, 5400000, base.P):
            self.assertEqual(self.call(delta), D.ORIGINAL)
        self.process.assert_not_called()

    def test_wrong_app(self):
        self.jobs[0]["app"]["id"] = 41
        self.assertEqual(self.call(), D.HOLD)

    def test_missing(self):
        self.jobs[0]["name"] = "other"
        self.assertEqual(self.call(), D.HOLD)

    def test_version(self):
        self.assertEqual(self.call(reviewed="b"*40), D.HOLD)
        self.get.assert_not_called()

    def test_cancel(self):
        self.jobs[0]["conclusion"] = "cancelled"
        self.assertEqual(self.call(), D.CANCELLED)

    def test_lost(self):
        self.get.side_effect = [{}, TimeoutError()]
        self.assertEqual(self.call(), D.HOLD)
        self.assertEqual(self.call(), D.HOLD)
        self.assertEqual(self.get.call_count, 2)

    def test_history(self):
        self.process.side_effect = TimeoutError()
        self.assertEqual(self.call(), D.HOLD)
        self.assertEqual(self.call(), D.HOLD)
        self.process.assert_called_once()
        self.get.assert_not_called()

    def test_neutral(self):
        self.jobs[0]["conclusion"] = "neutral"
        self.assertEqual(self.call(), D.HOLD)

    def test_skipped(self):
        self.jobs[0]["conclusion"] = "skipped"
        self.assertEqual(self.call(), D.HOLD)

    def test_expiry_during_history(self):
        with patch("time.time_ns", side_effect=[(base.TARGET+d)*1000000 for d in (70000,5400000)]):
            self.assertEqual(trial(base.TARGET, "mock", self.ledger, self.rules,
                                   "design", base.VERSION, base.VERSION), D.HOLD)
        self.get.assert_not_called()

    def test_bad_rules(self):
        self.rules.pop()
        self.assertEqual(self.call(), D.HOLD)
        self.get.assert_not_called()

    def test_wrong_response_version(self):
        self.jobs[0]["head_sha"] = "b"*40
        self.assertEqual(self.call(), D.HOLD)

    def test_disabled(self):
        import scheduled_ci_window as w
        self.assertIsNone(w.DEPLOYMENT)
        self.assertEqual(w.synchronous([]), D.ORIGINAL)
        self.process.assert_not_called()

    def test_bound(self):
        import scheduled_ci_window as w
        with patch("state.LINK_PR", 1), patch.object(w, "DEPLOYMENT", (base.TARGET,"mock",self.ledger,self.rules)), patch(
                "time.time_ns", return_value=base.TARGET*1000000):
            self.assertEqual(w.synchronous(["1","design",base.VERSION,base.VERSION]),D.GREEN)
        self.assertEqual(self.get.call_count,2)

    def test_duplicate(self):
        self.jobs.append(dict(self.jobs[0], id=99))
        self.get.side_effect = [dict(total_count=8,check_runs=self.jobs),
            dict(sha=base.VERSION,total_count=1,state="success",
                 statuses=[dict(context="Frozen guard (status)",state="success")])]
        self.assertEqual(self.call(), D.HOLD)

    def test_guard(self):
        self.get.side_effect = [dict(total_count=7,check_runs=self.jobs),
            dict(sha=base.VERSION,total_count=1,state="success",
                 statuses=[dict(context="other",state="success")])]
        self.assertEqual(self.call(), D.HOLD)

    def test_names(self):
        self.rules[0] = ("other",42)
        self.jobs[0]["name"] = "other"
        self.assertEqual(self.call(),D.HOLD)
        self.process.assert_not_called()

    def test_extra_rule(self):
        self.rules.append(self.rules[0])
        self.assertEqual(self.call(),D.HOLD)
        self.process.assert_not_called()

    def test_bool_rule(self):
        self.rules[0] = (self.rules[0][0],True)
        self.jobs[0]["app"]["id"] = 1
        self.assertEqual(self.call(),D.HOLD)
        self.process.assert_not_called()

    def test_zero(self):
        self.rules[0] = (self.rules[0][0],0)
        self.assertEqual(self.call(),D.HOLD)
        self.process.assert_not_called()

    def test_bool_app(self):
        self.rules[0] = (self.rules[0][0],1)
        self.jobs[0]["app"]["id"] = True
        self.assertEqual(self.call(),D.HOLD)

    def test_manual(self):
        self.history = base.page(latest=base.TARGET+base.P)
        self.history["runs"][0].update(trigger="manual")
        self.assertEqual(self.call(),D.HOLD)
        self.get.assert_not_called()

    def test_delayed(self):
        self.history = base.page(latest=base.TARGET+base.P)
        self.config["nextRunAt"] += base.P
        self.assertEqual(self.call(),D.HOLD)
        self.get.assert_not_called()

    def test_ledger_type(self):
        from unittest.mock import Mock
        self.ledger = Mock()
        self.assertEqual(self.call(),D.HOLD)
        self.ledger.verify.assert_not_called()

    def test_verify_first(self):
        self.path.chmod(0o644)
        self.assertEqual(self.call(),D.HOLD)
        self.assertFalse(self.path.with_name("entered").exists())
        self.process.assert_not_called()

    def test_invalid_slot(self):
        with patch("time.time_ns", return_value=(base.TARGET+1000)*1000000):
            self.assertEqual(trial(base.TARGET+1,"mock",self.ledger,self.rules,
                                   "design",base.VERSION,base.VERSION),D.HOLD)
        self.assertFalse(self.path.with_name("entered").exists())

    def test_clock_back(self):
        with patch("time.time_ns",side_effect=[base.TARGET*1000000,(base.TARGET-1)*1000000]):
            self.assertEqual(trial(base.TARGET,"mock",self.ledger,self.rules,
                                   "design",base.VERSION,base.VERSION),D.HOLD)
        self.get.assert_not_called()

    def refresh(self, failure=None, expected=base.VERSION, delta=70000, number="1"):
        import state, scheduled_ci_window as w
        from concurrent.futures import ThreadPoolExecutor
        row=dict(number=1,merge_candidate=True,merge_kind="design",
                 head_sha=base.VERSION, linked_review=base.VERSION)
        with patch.object(w,"DEPLOYMENT",(base.TARGET,"mock",self.ledger,self.rules)), patch(
                "time.time_ns",return_value=(base.TARGET+delta)*1000000), patch.object(state,"LINK_PR",1), patch.object(
                state,"collect",return_value=([],[],[],[]),side_effect=failure) as collect, patch.object(
                state,"judge",return_value=dict(halt=[],open_loop_prs=[row])):
            def run(_):
                try:
                    return w.receive(w.refresh(number,expected))
                except (OSError,ValueError,KeyboardInterrupt):
                    return D.HOLD
            with ThreadPoolExecutor(3) as pool:
                results=list(pool.map(run,range(3)))
            return collect.call_count,results

    def test_race_refresh(self):
        calls,results=self.refresh()
        self.assertEqual(calls,1)
        self.assertCountEqual(results,[D.HOLD,D.GREEN,D.HOLD])
        self.assertEqual(self.get.call_count,2)

    def test_uncertain_refresh(self):
        self.assertEqual(self.refresh(TimeoutError()),(1,[D.HOLD]*3))
        self.get.assert_not_called()

    def test_refresh_interrupt(self):
        self.assertEqual(self.refresh(KeyboardInterrupt()),(1,[D.HOLD]*3))
        self.get.assert_not_called()

    def test_refresh_version(self):
        self.assertEqual(self.refresh(expected="b"*40),(1,[D.HOLD]*3))
        self.get.assert_not_called()

    def test_refresh_outside(self):
        for kw in [dict(number="2"),dict(delta=5400000)]:
            self.assertEqual(self.refresh(**kw),(0,[D.ORIGINAL]*3))
        self.get.assert_not_called()

    def test_preflight(self):
        import state, scheduled_ci_window as w
        from unittest.mock import Mock
        with patch.object(w,"DEPLOYMENT",None):
            self.assertEqual(w.refresh("1",base.VERSION),{"outside":True})
        with patch("time.time_ns",return_value=base.TARGET*1000000), patch.object(
                state,"collect") as collect, patch.object(state,"LINK_PR",1), patch.object(
                w,"DEPLOYMENT",(base.TARGET,"mock",self.ledger,self.rules)):
            for pin in (None,True,0,-1,"1"):
                with self.subTest(pin=pin), patch.object(state,"LINK_PR",pin), self.assertRaises(ValueError):
                    w.refresh("2",base.VERSION)
            for number in ("01","x","１","-1",""):
                with self.subTest(number=number), self.assertRaises(ValueError):
                    w.refresh(number,base.VERSION)
            with patch.object(w,"DEPLOYMENT",(base.TARGET+1,"mock",self.ledger,self.rules)), self.assertRaises(ValueError):
                w.refresh("1",base.VERSION)
            fake = Mock()
            with patch.object(w,"DEPLOYMENT",(base.TARGET,"mock",fake,self.rules)), self.assertRaises(ValueError):
                w.refresh("1",base.VERSION)
            fake.verify.assert_not_called()
            with self.assertRaises(ValueError):
                w.refresh("1","bad")
            self.path.chmod(0o644)
            with self.assertRaises(ValueError):
                w.refresh("1",base.VERSION)
            self.assertFalse(self.path.with_name("refresh_started").exists())
            collect.assert_not_called()

    def test_entered_before_refresh(self):
        self.path.with_name("entered").mkdir()
        self.assertEqual(self.refresh(),(0,[D.HOLD]*3))

    def test_spent_before_refresh(self):
        self.path.with_name("spent").mkdir()
        self.assertEqual(self.refresh(),(0,[D.HOLD]*3))

    def test_cross_window(self):
        import state, scheduled_ci_window as w
        row=dict(number=1,merge_candidate=True,merge_kind="design",head_sha=base.VERSION,
                 linked_review=base.VERSION)
        with patch.object(w,"DEPLOYMENT",(base.TARGET,"mock",self.ledger,self.rules)), patch(
                "time.time_ns",side_effect=[base.TARGET*1000000,(base.TARGET+5400000)*1000000]), patch.object(
                state,"LINK_PR",1), patch.object(state,"collect",return_value=([],[],[],[])), patch.object(
                state,"judge",return_value=dict(halt=[],open_loop_prs=[row])):
            self.assertEqual(w.receive(w.refresh("1",base.VERSION)),D.HOLD)
            self.get.assert_not_called()

    def test_outside_only(self):
        import scheduled_ci_window as w
        self.assertEqual(w.receive({"outside":True}),D.ORIGINAL)
        for value in (True,False,"yes"):
            self.assertEqual(w.receive(dict(outside=value,halt=[],open_loop_prs=[])),D.HOLD)

    def test_refresh_duplicate_rows(self):
        import state, scheduled_ci_window as w
        row=dict(number=1,merge_candidate=True,merge_kind="design",head_sha=base.VERSION,
                 linked_review=base.VERSION)
        with patch.object(w,"DEPLOYMENT",(base.TARGET,"mock",self.ledger,self.rules)), patch(
                "time.time_ns",return_value=base.TARGET*1000000), patch.object(
                state,"LINK_PR",1), patch.object(state,"collect",return_value=([],[],[],[])), patch.object(
                state,"judge",return_value=dict(halt=[],open_loop_prs=[row,row])), self.assertRaises(ValueError):
            w.refresh("1",base.VERSION)

    def test_bad_outside_never_delegates(self):
        import scheduled_ci_window as w
        state = dict(halt=[], open_loop_prs=[dict(number=1, merge_candidate=True,
                     merge_kind="design", head_sha=base.VERSION, linked_review=base.VERSION)])
        with patch.object(w,"from_state") as delegate:
            for value in (1, 0, 1.0, 0.0, -1, 0.5, "true", "1", "", False, None, [], {}):
                with self.subTest(value=value):
                    self.assertIs(w.receive({"outside":value}),D.HOLD)
                    self.assertIs(w.receive(dict(state,outside=value)),D.HOLD)
            for value in (None, 1, [], {}, "outside", {"halt":[]}, {"open_loop_prs":[]},
                          dict(state,outside=True), {"outside":True,"extra":None}):
                self.assertIs(w.receive(value),D.HOLD)
            self.assertIs(w.receive({"outside":True}),D.ORIGINAL)
            delegate.assert_not_called()
        self.process.assert_not_called()
        self.get.assert_not_called()
