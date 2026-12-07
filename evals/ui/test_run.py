import importlib.util
from pathlib import Path
import tempfile
import unittest

spec = importlib.util.spec_from_file_location("ui_eval", Path(__file__).with_name("run.py"))
run = importlib.util.module_from_spec(spec)
spec.loader.exec_module(run)


class Reports(unittest.TestCase):
    def result(self, condition, **changes):
        return dict(task="dialog", condition=condition, sample=0,
                    prompt_sha256="same", framework_commit="same", javascript_bytes=20,
                    **{"pass": True}, **changes)

    def test_only_complete_pairs_count(self):
        report = run.summarize([self.result("guided")])
        self.assertEqual(report["paired_trials"], 0)
        self.assertEqual(report["unpaired_trials"], 1)

    def test_mismatched_prompts_rejected(self):
        other = self.result("unguided")
        other["prompt_sha256"] = "different"
        with self.assertRaisesRegex(ValueError, "same prompt"):
            run.summarize([self.result("guided"), other])

    def test_duplicate_results_rejected(self):
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            run.summarize([self.result("guided"), self.result("guided")])

    def test_calibration_excluded(self):
        report = run.summarize([self.result("golden"), self.result("baseline")])
        self.assertEqual(report["paired_trials"], 0)

    def test_trial_binary_outputs_are_distinct(self):
        first = run.trial_binary_name(Path("/tmp/trial-one"))
        second = run.trial_binary_name(Path("/tmp/trial-two"))
        self.assertNotEqual(first, second)
        self.assertEqual(first, run.trial_binary_name(Path("/tmp/trial-one")))

    def test_preparation_separates_guidance(self):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            for condition in ("guided", "unguided"):
                run.write_trial(root / condition, "dialog", condition, 0)
            self.assertEqual((root / "guided/PROMPT.md").read_text(), (root / "unguided/PROMPT.md").read_text())
            self.assertTrue((root / "guided/.agents/skills/build-ui/SKILL.md").is_file())
            self.assertFalse((root / "unguided/.agents").exists())
            with self.assertRaises(FileExistsError):
                run.write_trial(root / "unguided", "dialog", "unguided", 0)


class FalsePositiveChecks(unittest.TestCase):
    class ClientOnlyBrowser:
        """A page can paint every expected DOM state without contacting the server."""
        def js(self, expression):
            return [] if expression == "uiChecks.auditDocument()" else True
        def navigate(self, *_args):
            pass
        def key(self, *_args):
            pass
        def wait(self, *_args):
            return True

    def test_client_only_form_cannot_pass(self):
        checks = run.grade_browser(self.ClientOnlyBrowser(), "http://127.0.0.1/", "form", [])
        self.assertFalse(all(check["pass"] for check in checks))
        self.assertFalse(next(c["pass"] for c in checks if c["name"] == "server received invalid and valid submissions"))

    def test_fake_live_update_cannot_pass(self):
        checks = run.grade_browser(self.ClientOnlyBrowser(), "http://127.0.0.1/", "live", [])
        self.assertFalse(all(check["pass"] for check in checks))

    def test_different_actual_frameworks_rejected(self):
        first = Reports().result("guided")
        second = Reports().result("unguided")
        first["framework_sha256"] = "old"
        second["framework_sha256"] = "new"
        with self.assertRaisesRegex(ValueError, "framework_sha256"):
            run.summarize([first, second])


if __name__ == "__main__":
    unittest.main()
