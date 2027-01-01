# What a task costs before a line of it is written

Twenty tasks of one app, and for each what somebody has to read and ask to do it right who knows Rust and has never seen Scion. There is
no model in it, no network and no estimate: `count.py` asks the `scion` binary, reads files, and adds up bytes. It takes about ten seconds.

```sh
python3 benchmarks/context/count.py --scion target/debug/scion                       # all twenty
python3 benchmarks/context/count.py paywall widget --scion target/debug/scion        # some
python3 benchmarks/context/count.py --scion new --json after.json --against before.json
python3 benchmarks/context/count.py --scion target/debug/scion --against benchmarks/context/baseline.json   # what the first version needed
python3 benchmarks/context/count_test.py                                             # the counter finds what is planted
```

## What is counted

| Column | What |
|---|---|
| bytes | everything that was read: the app's `AGENTS.md`, the guides it sends one to before a screen is written, the answer of `scion docs --task`, the files of the app that change, and each look-up |
| reads | how many files and answers that were |
| commands | each question to `scion`, and what builds and verifies the result |
| failures | an untrue answer, a dead end, and a fact that no tool gives, so that one has to know which file of Scion's source has it |

The path is the same for every task and every version:

1. Read `AGENTS.md`, and what it says is to be read before a screen.
2. Ask `scion docs --task` with the task as it stands in `tasks.json`.
3. Take the names of Scion that the finished code uses. Those that were not shown yet as code are asked for with `scion api show`: together
   where the binary can do that, and else one by one. The names in the files of `scion new` cost nothing.
4. Look for the facts that are no names of the API (a line of `scion.toml`, a command). What was not shown is read where it stands.
5. Prove it with the commands that `AGENTS.md` names for that: the tests, `scion check` and `scion verify`, or the one that runs all three.
6. Ask what stopped the first person who did the task by hand. The answer has to lead to the right name.

## What is where

- `tasks.json`: the task in plain words, its finished files, its facts, what was asked in vain, what verifies it.
- `baseline.json`: the first count, at `d5d6976a`. A change that makes it no smaller is not worth having.
- `heldout.json`: twelve more tasks with the names each needs. The rule for the names in an answer was not made with them.
- `app/`: the finished files, as they lie over the app that `scion new shop --with-skills` makes. They compile, and their tests pass.

## What it does not say

- **Not what a coding assistant spends.** One that reads less may ask more, or fail and try again. That needs runs with a model: *not executed*.
- One person wrote the tasks and did them, and the same person changed the tools afterwards. The tasks were fixed before the first change.
- A name counts as known when it was shown as code. Whether it was understood is not measured.
