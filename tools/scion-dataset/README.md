# scion-dataset

Compiler-verified training data for a `scion-dev` LoRA, and an eval that measures it.

A teacher model behind any OpenAI-compatible endpoint writes Scion screens with `llms.txt` and
`ai/SKILL.md` as context. Every answer goes through the same three gates an app ships through:

1. `cargo check` (warnings are errors, `unsafe` forbidden),
2. `scion check --strict` (zero diagnostics of any severity),
3. the `scion verify` audit (`scion_cli::verify::run_verify_with_builder`: 22 device / theme /
   font-scale scenarios, overflow, 44pt targets, truncation, overlap, a11y labels, frame budget).

Failures go back to the teacher with the exact diagnostics, up to 3 repair turns. Only
trajectories that end with all three clean are exported. Python 3.10+ standard library only.

## Layout

| Path | What |
| --- | --- |
| `prompts/train_seeds.jsonl` | 100 seeds: screens, flows, networking, state, layout, theme, motion, refactors and bug fixes (the last two carry `input_code`) |
| `prompts/eval_seeds.jsonl` | 20 held-out seeds, disjoint from training (ids, prompt text and input code are checked by the tests) |
| `generate_traces.py` | generate -> verify -> repair, then export |
| `eval_scion.py` | pass@1 and after-repair pass rates per gate, repair turns, output tokens |
| `scion_dataset/workspace.py` | the harness: a reused two-crate workspace (`app` + `verifier`) under `--workdir` |
| `tests/test_pipeline.py` | fast tests with fakes; end-to-end tests with a local stub server and the real gates |

## Run

```sh
cargo build -p scion-cli --bin scion          # the harness uses target/debug/scion (or $SCION_BIN)
export SCION_GEN_BASE_URL=http://127.0.0.1:8080/v1 SCION_GEN_MODEL=teacher SCION_GEN_API_KEY=...
python3 tools/scion-dataset/generate_traces.py --samples 2          # --limit 5 for a smoke run
python3 tools/scion-dataset/eval_scion.py --system skill            # prompted base model
python3 tools/scion-dataset/eval_scion.py --system compact          # fine-tuned scion-dev
python3 tools/scion-dataset/eval_scion.py --system none             # bare base model
```

The first verification builds the harness dependencies once; after that all three gates take
about 1 s per sample on an M1 (measured with the cargo build cache warm). The workspace is
reused, so run one generator per `--workdir`.

## Output

- `out/sft_clean.jsonl`: `{"id", "messages": [system, user, assistant], "meta"}`. The answer is
  the teacher's own text (with `reasoning_content` when the server returned reasoning) when it
  passed first time; after repairs it is the verified file alone, because the repair prose talks
  about diagnostics the single-turn prompt never shows.
- `out/agent_traces.jsonl`: the real diagnostic -> fix conversation for trajectories that needed
  repairs. Turns without code and turns repeating the previous code are dropped.
- `out/raw/<seed>-<n>.json`: every trajectory, accepted or rejected, with each gate's result.

Both exports swap the long system context for `COMPACT_HEADER` (`scion_dataset/loop.py`) so
the fine-tuned model has to carry the API itself. Records are de-duplicated by prompt + final
code (comments and whitespace ignored), also across reruns. Messages are plain OpenAI-style
`role` / `content` (+ `reasoning_content`); the trainer applies the student model's own chat
template, so nothing here is specific to one tokenizer.

Before a long run, read `ai/API_FREEZE_CHECKLIST.md`: an API that changes after generation turns
every trajectory that used it into wrong training signal.

## Test

```sh
python3 -m unittest discover -s tools/scion-dataset/tests                      # fast, fakes
SCION_DATASET_E2E=1 python3 -m unittest discover -s tools/scion-dataset/tests  # + real gates
```
