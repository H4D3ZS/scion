import datetime
import importlib.util
import pathlib
import unittest

path = pathlib.Path(__file__).with_name("check-advisories.py")
spec = importlib.util.spec_from_file_location("check_advisories", path)
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

TODAY = datetime.date(2026, 6, 1)
ID = "RUSTSEC-2026-0001"
ENTRY = {"id": ID, "reason": "not reachable; expires 2026-06-30"}


def problems(audit, deny, doc=f"## {ID}"):
    return check.problems({"advisories": audit}, {"advisories": deny}, doc, TODAY)


class CheckAdvisories(unittest.TestCase):
    def test_agreement_passes(self):
        self.assertEqual(problems({"ignore": []}, {"version": 2, "ignore": []}), [])
        self.assertEqual(problems({"ignore": [ID]}, {"ignore": [ENTRY]}), [])

    def test_a_difference_either_way_fails(self):
        self.assertIn("does not accept it", problems({"ignore": [ID]}, {"ignore": []})[0])
        self.assertIn("is missing", problems({"ignore": []}, {"ignore": [ENTRY]})[0])

    def test_an_entry_needs_a_reason_a_date_and_a_section(self):
        self.assertEqual(len(problems({"ignore": [ID]}, {"ignore": [ID]})), 1)
        late = {**ENTRY, "reason": "expires 2026-05-31"}
        self.assertIn("expired", problems({"ignore": [ID]}, {"ignore": [late]})[0])
        self.assertIn("not explained", problems({"ignore": [ID]}, {"ignore": [ENTRY]}, doc="")[0])

    def test_nothing_else_may_hide_an_advisory(self):
        self.assertEqual(len(problems({"severity_threshold": "high"}, {"unmaintained": "none"})), 2)
        self.assertEqual(len(problems({}, {"ignore": [{"crate": "chrono"}]})), 1)


if __name__ == "__main__":
    unittest.main()
