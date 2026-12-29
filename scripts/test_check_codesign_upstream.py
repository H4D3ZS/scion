import importlib.util
import pathlib
import unittest

path = pathlib.Path(__file__).with_name("check-codesign-upstream.py")
spec = importlib.util.spec_from_file_location("check_codesign_upstream", path)
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

SOURCE = {"crate": "apple-codesign", "version": "0.29.0", "sha256": "aa", "reviewed": "r1"}
RELEASE = {"vers": "0.29.0", "cksum": "aa", "yanked": False}


def commit(sha):
    return {"sha": sha, "commit": {"message": f"fix {sha}\n\nmore"}}


class Files(unittest.TestCase):
    def test_a_fresh_table_has_no_problems(self):
        ours = {"a": "1", "b": "2", "c": "3"}
        rows = check.table({"a": "1", "b": "9", "gone": "4"}, ours)
        self.assertEqual([row[0] for row in rows], ["identical", "modified", "added"])
        self.assertEqual(check.problems(rows, ours), [])

    def test_an_edit_that_was_not_recorded_is_found(self):
        rows = check.table({"a": "1", "b": "9"}, {"a": "1", "b": "2"})
        self.assertIn("changed", check.problems(rows, {"a": "5", "b": "2"})[0])
        self.assertIn("listed as modified", check.problems(rows, {"a": "1", "b": "9"})[0])
        self.assertIn("not in", check.problems(rows, {"a": "1", "b": "2", "c": "3"})[0])
        self.assertIn("gone", check.problems(rows, {"a": "1"})[0])


class Upstream(unittest.TestCase):
    def test_nothing_new(self):
        self.assertEqual(check.news(SOURCE, [RELEASE], [commit("r1"), commit("r0")]), [])

    def test_a_release_a_commit_and_a_yank_are_reported(self):
        newer = {"vers": "0.30.0", "cksum": "bb", "yanked": False}
        self.assertIn("0.30.0", check.news(SOURCE, [RELEASE, newer], [commit("r1")])[0])
        self.assertEqual(check.news(SOURCE, [RELEASE, {**newer, "yanked": True}], [commit("r1")]), [])
        self.assertIn("fix r2", check.news(SOURCE, [RELEASE], [commit("r2"), commit("r1")])[0])
        self.assertIn("yanked", check.news(SOURCE, [{**RELEASE, "yanked": True}], [commit("r1")])[0])

    def test_another_archive_under_the_same_version_is_reported(self):
        self.assertIn("not the archive", check.news(SOURCE, [{**RELEASE, "cksum": "cc"}], [commit("r1")])[0])


if __name__ == "__main__":
    unittest.main()
