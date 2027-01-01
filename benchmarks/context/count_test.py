#!/usr/bin/env python3
"""The counter finds what is planted, and does not take a word of prose for a signature. No `scion` and no build needed."""
import importlib.util, pathlib, unittest

HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("count", HERE / "count.py")
count = importlib.util.module_from_spec(spec)
spec.loader.exec_module(count)


def item(path, kind):
    return count.FIELD.join(["A", path, kind, "", "", "", "1", "", "", "", "", ""])


API = count.Api("\n".join([
    item("scion::prelude::NodeBuilder::max_lines", "method"), item("scion::prelude::ChartBar::new", "method"),
    item("scion::prelude::bar_chart", "fn"), item("scion::prelude::ChartBar", "struct"),
    item("scion::prelude::Appearance::Dark", "variant"), item("scion::prelude::Signal::get", "method"),
    item("scion::sdk::app_group::show", "fn"), "C" + count.FIELD + "sdk",
]))


class Names(unittest.TestCase):
    def test_what_a_file_uses(self):
        code = '''use scion::prelude::{bar_chart, other};
        fn helper() {}
        // text.max_lines(1) in a comment
        fn screen() { let a = ChartBar::new("Appearance::Dark", 1.0); helper(); x.get().max_lines(1); bar_chart(cx); app_group::show("a", &b) }'''
        self.assertEqual(API.used_in(code), {"ChartBar::new", ".max_lines", "bar_chart", "app_group::show"})

    def test_an_address_is_no_comment(self):
        self.assertEqual(count.outline('f("https://a.b");\ng(1); // say "hi\nh("x");'), 'f("");\ng(1); \nh("");')

    def test_a_function_of_its_own_is_not_the_frameworks(self):
        self.assertEqual(API.used_in("fn bar_chart() {} fn f() { bar_chart() }"), set())

    def test_a_word_of_prose_is_no_signature(self):
        for text, name, known in [
            ("It keeps max lines, max_lines too.", ".max_lines", False), ("NodeBuilder::max_lines(n: u32) -> Self", ".max_lines", True),
            ("`max_lines`", ".max_lines", True), ("enum Appearance { System, Light, Dark }", "Appearance::Dark", True),
            ("enum Other { Dark } Appearance", "Appearance::Dark", False), ("a bar_chart is nice", "bar_chart", False),
            ("bar_chart<'a>(cx: ..)", "bar_chart", True), ("struct ChartBar { label: String }", "ChartBar::new", False),
        ]:
            self.assertEqual(count.knows(text, name), known, f"{name} in {text}")


class Fake:
    """Answers as `scion` does, from a table."""

    def __init__(self, app, framework, answers):
        self.app, self.framework, self.answers, self.several = app, framework, answers, False

    def ask(self, *args):
        return self.answers.get(args[0:2], (1, "error: nothing"))


class Counting(unittest.TestCase):
    def setUp(self):
        import tempfile
        self.folder = tempfile.TemporaryDirectory()
        self.app = pathlib.Path(self.folder.name)
        (self.app / "AGENTS.md").write_text("- Writing any app code -> read `scion` first.\n")
        skill = self.app / ".agents/skills/scion"
        skill.mkdir(parents=True)
        (skill / "SKILL.md").write_text("x" * 1000)

    def tearDown(self):
        self.folder.cleanup()

    def count(self, answers, **task):
        task = {"id": "t", "task": "a task", "solution": [], "verify": ["cargo test", "scion check", "scion verify"], **task}
        return count.count(task, Fake(self.app, self.app, answers), API, set())

    def test_a_skill_that_everybody_is_sent_to_costs_its_bytes(self):
        with_it = self.count({})["bytes"]
        before = (self.app / "AGENTS.md").stat().st_size
        (self.app / "AGENTS.md").write_text("- `scion`: the whole guide, when the answer was not enough.\n")
        self.assertEqual(with_it - before - (self.count({})["bytes"] - (self.app / "AGENTS.md").stat().st_size), 1000)

    def test_one_command_proves_a_task_where_the_app_says_so(self):
        three = self.count({}, verify=["scion new feature x", "cargo test", "scion check", "scion verify"])
        (self.app / "AGENTS.md").write_text("scion verify --gate\n")
        one = self.count({}, verify=["scion new feature x", "cargo test", "scion check", "scion verify"])
        self.assertEqual((three["commands"], one["commands"]), (5, 3))
        self.assertIn("scion new feature x", one["ran"])

    def test_names_are_asked_for_together_where_that_works(self):
        (self.app / "a.rs").write_text("")
        here, count.HERE = count.HERE, self.app
        try:
            (self.app / "app").mkdir()
            (self.app / "app/new.rs").write_text("fn f() { bar_chart(); x.max_lines(1) }")
            answers = {("api", "show"): (0, "bar_chart(..) NodeBuilder::max_lines(..)")}
            tools = Fake(self.app, self.app, answers)
            task = {"id": "t", "task": "a task", "solution": ["new.rs"], "verify": ["cargo test", "scion check", "scion verify"]}
            tools.several = True
            together = count.count(task, tools, API, set())
            self.assertEqual([c for c in together["ran"] if "show" in c], ["scion api show max_lines bar_chart"])
        finally:
            count.HERE = here

    def test_an_untrue_answer_a_dead_end_and_an_unnamed_file_are_failures(self):
        (self.app / "GUIDE.md").write_text("[links]")
        found = self.count(
            {("docs", "--task"): (0, "Scion has no widgets."), ("api", "show"): (1, "no such API")},
            facts=[{"what": "the scheme", "find": r"\[links\]", "else": "GUIDE.md"}],
            false=[{"what": "no widgets", "find": "has no widgets"}],
            asked=[{"what": "x", "run": ["api", "show", "x"], "leads_to": "y"}],
        )
        self.assertEqual(found["failures"], 3, found["why"])
        self.assertEqual(self.count({("docs", "--task"): (0, "[links]")}, facts=[{"what": "the scheme", "find": r"\[links\]", "else": "GUIDE.md"}])["failures"], 0)

    def test_a_fact_that_is_nowhere_stops_the_count(self):
        (self.app / "GUIDE.md").write_text("nothing")
        with self.assertRaises(SystemExit):
            self.count({}, facts=[{"what": "x", "find": "never written", "else": "GUIDE.md"}])


if __name__ == "__main__":
    unittest.main()
