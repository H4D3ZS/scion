#!/usr/bin/env python3
"""Counts what twenty tasks of a real app cost somebody who has Scion's tools and has never seen Scion.

usage: count.py [task ...] [--json <file>] [--against <file>] [--scion <binary>] [--framework <checkout>]

No model, no network, no build: it asks the `scion` binary and reads files. See README.md for what is counted and why.
"""
import argparse, concurrent.futures, functools, json, os, pathlib, re, subprocess, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent
FIELD, NEWLINE = "\x1f", "\x1e"
COLUMNS = ("bytes", "reads", "commands", "failures")
# In every Rust file, or in the standard library too: a use of one of these says nothing about Scion.
PLAIN = set("""new default clone get set len iter map push pop remove insert find filter collect into to_string trim ok err unwrap_or
unwrap_or_default unwrap_or_else map_or map_or_else expect and_then is_some_and is_none_or enumerate cloned position with id text name
to_lowercase contains is_empty parse strip_prefix round last count next then take first any all from min max Some None Ok Err Self
String Vec Option Result Box Rc Cell checked_mul format println eprintln panic assert assert_eq matches read path display load
map_err into_iter find_map message kind take state value replace extend rev""".split())


def outline(code):
    """Rust without comments, strings and `use` lines."""
    # In one go: an address in a string is no comment, and a quote in a comment begins no string.
    code = re.sub(r'"(?:\\.|[^"\\])*"|//[^\n]*', lambda m: '""' if m[0][0] == '"' else "", code)
    return re.sub(r"(?m)^\s*(pub )?use [^;]*;", "", code)


class Api:
    """The public names, from `scion api dump`."""

    def __init__(self, dump):
        self.members, self.free = {}, {}
        for line in dump.splitlines():
            field = line.split(FIELD)
            if field[0] != "A":
                continue
            path, kind = field[1], field[2]
            parts = path.split("::")
            if kind in ("method", "field", "variant"):
                self.members.setdefault(parts[-1], []).append((parts[-2], kind, path))
            elif kind != "module":
                self.free.setdefault(parts[-1], []).append((parts[-2], kind, path))

    def used_in(self, code):
        """The API names that `code` uses, as somebody has to know them: `Owner::name`, `.name` or `name`."""
        code = outline(code)
        own = set(re.findall(r"\b(?:fn|struct|enum|const|static|mod|trait|type|let(?: mut)?)\s+(\w+)", code))
        found = set()
        for owner, name in re.findall(r"\b(\w+)::(\w+)", code):
            if owner in own or name in PLAIN and owner not in self.free:
                continue
            if any(o == owner for o, _, _ in self.members.get(name, []) + self.free.get(name, [])):
                found.add(f"{owner}::{name}")
        for name in re.findall(r"\.(\w+)\s*(?:::<[^>]*>)?\(", code):
            if name not in PLAIN and any(kind == "method" for _, kind, _ in self.members.get(name, [])):
                found.add(f".{name}")
        for name in re.findall(r"(?<![:.\w])(\w+)\s*(?:::<[^>]*>)?\(", code):
            if name not in PLAIN and name not in own and any(kind == "fn" for _, kind, _ in self.free.get(name, [])):
                found.add(name)
        return found


def knows(text, name):
    """Whether `text` shows how `name` is written in code. A word of prose does not count."""
    last = re.escape(name.split("::")[-1].lstrip("."))
    if name.startswith("."):
        return re.search(rf"(?:\.|::){last}\s*(?:<[^>]*>)?\(|\bfn {last}\b|`{last}[`(]", text) is not None
    if "::" in name:
        owner = re.escape(name.split("::")[-2])
        # A method of a type, or a variant in the line of its enum.
        return re.search(rf"\b{owner}::{last}\b|\benum {owner} \{{[^}}]*\b{last}\b|\bstruct {owner} \{{[^}}]*\b{last}:", text) is not None
    return re.search(rf"\b{last}\s*(?:<[^>]*>)?\(|\bfn {last}\b", text) is not None


class Tools:
    def __init__(self, scion, framework, app):
        self.scion, self.framework, self.app = scion, framework, app
        # Whether one question can be about several names.
        self.several = self.ask("api", "show", "bar_chart", "tab_dock")[0] == 0

    @functools.lru_cache(maxsize=None)
    def ask(self, *args):
        done = subprocess.run([self.scion, *args], capture_output=True, text=True, cwd=self.app, stdin=subprocess.DEVNULL)
        return done.returncode, done.stdout + done.stderr


def told_to_read(agents, app):
    """The files that the app's own AGENTS.md tells somebody to read before they write a screen."""
    out = []
    for line in re.sub(r"\n\s+", " ", agents).splitlines():
        if re.match(r"- Writing (any app code|or changing a UI screen)", line):
            for skill in re.findall(r"read `([\w-]+)`", line):
                path = app / ".agents" / "skills" / skill / "SKILL.md"
                if path.is_file():
                    out.append(path)
    return out


def count(task, tools, api, scaffold_names):
    app, framework = tools.app, tools.framework
    reads, failures, commands = [], [], []

    def read(what, text):
        reads.append((what, len(text.encode()), text))

    def ask(*args):
        commands.append("scion " + " ".join(args))
        code, text = tools.ask(*args)
        read(commands[-1], text)
        return code, text

    agents = (app / "AGENTS.md").read_text()
    read("AGENTS.md", agents)
    for path in told_to_read(agents, app):
        read(str(path.relative_to(app)), path.read_text())
    ask("docs", "--task", task["task"])
    solution = []
    for part in task["solution"]:
        # Of a file that several tasks change, the lines that are this one's.
        name, lines = (part["file"], part["lines"]) if isinstance(part, dict) else (part, "")
        if (app / name).is_file():
            read(name, (app / name).read_text())
        if name.endswith(".rs"):
            text = outline((HERE / "app" / name).read_text())
            solution.append("\n".join(line for line in text.splitlines() if re.search(lines, line)))
    seen = lambda: "\n".join(text for _, _, text in reads)

    needed = set().union(*map(api.used_in, solution))
    missing = [name for name in sorted(needed - scaffold_names) if not knows(seen(), name)]
    if tools.several and len(missing) > 1:
        ask("api", "show", *(name.lstrip(".") for name in missing))
    for name in missing:
        if not knows(seen(), name):
            ask("api", "show", name.lstrip("."))
    for fact in task.get("facts", []):
        if re.search(fact["find"], seen()):
            continue
        source = fact["else"]
        if isinstance(source, list):
            ask(*source)
        else:
            # No tool prints it: somebody has to know the file, and to have the framework's source.
            read(source, (framework / source).read_text())
            failures.append(f"no tool says it: {fact['what']} ({source})")
        if not re.search(fact["find"], seen()):
            sys.exit(f"{task['id']}: `{fact['find']}` is not in {source} either")
    for wrong in task.get("false", []):
        if re.search(wrong["find"], seen()):
            failures.append(f"untrue: {wrong['what']}")
    for asked in task.get("asked", []):
        code, text = ask(*asked["run"])
        if not re.search(asked["leads_to"], text):
            failures.append(f"dead end: {asked['what']}")
    # What proves a task is what the app's own AGENTS.md says does: one command where it names one.
    *making, tests, check, verify = task["verify"]
    commands += making + (["scion verify --gate"] if "scion verify --gate" in agents else [tests, check, verify])
    return {
        "bytes": sum(size for _, size, _ in reads), "reads": len(reads), "commands": len(commands), "failures": len(failures),
        "read": [[what, size] for what, size, _ in reads], "ran": commands, "why": failures,
    }


def main():
    options = argparse.ArgumentParser(usage=__doc__.split("\n\n")[1].removeprefix("usage: "))
    options.add_argument("tasks", nargs="*")
    options.add_argument("--json")
    options.add_argument("--against")
    options.add_argument("--scion", default=os.environ.get("SCION_BIN", "scion"))
    options.add_argument("--framework", default=str(HERE.parent.parent))
    options = options.parse_args()
    framework, scion = pathlib.Path(options.framework).resolve(), options.scion
    if "/" in scion:
        scion = str(pathlib.Path(scion).expanduser().resolve())
    tasks = json.loads((HERE / "tasks.json").read_text())
    unknown = set(options.tasks) - {task["id"] for task in tasks}
    if unknown:
        sys.exit(f"no such task: {', '.join(sorted(unknown))}")
    tasks = [task for task in tasks if not options.tasks or task["id"] in options.tasks]
    with tempfile.TemporaryDirectory() as folder:
        made = subprocess.run([scion, "new", "shop", "--scion-path", str(framework), "--with-skills"], cwd=folder, capture_output=True, text=True)
        if made.returncode:
            sys.exit(f"scion new: {made.stdout}{made.stderr}")
        app = pathlib.Path(folder).resolve() / "shop"
        tools = Tools(scion, framework, app)
        api = Api(tools.ask("api", "dump")[1])
        # What the generated screens show does not have to be looked up. Nobody is told to read them all, so they cost nothing.
        scaffold = set().union(*(api.used_in(path.read_text()) for path in app.rglob("*.rs")))
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
            counts = dict(zip((task["id"] for task in tasks), pool.map(lambda task: count(task, tools, api, scaffold), tasks)))
    if options.json:
        pathlib.Path(options.json).write_text(json.dumps(counts, indent=1, ensure_ascii=False) + "\n")
    before = json.loads(pathlib.Path(options.against).read_text()) if options.against else {}
    total = {column: 0 for column in COLUMNS}
    was = dict(total)
    print(f"{'task':14}" + "".join(f"{column:>18}" for column in COLUMNS))
    for name, row in counts.items():
        cells = ""
        for column in COLUMNS:
            total[column] += row[column]
            old = before.get(name, {}).get(column)
            was[column] += old or 0
            cells += f"{row[column] if old is None else f'{old} > {row[column]}':>18}"
        print(f"{name:14}{cells}")
        for why in row["why"]:
            print(f"{'':16}{why}")
    print(f"{'all':14}" + "".join(f"{f'{was[c]} > {total[c]}' if before else total[c]:>18}" for c in COLUMNS))


if __name__ == "__main__":
    main()
