# Hindsight as a memory provider for Scion: evaluation and decision

2026-12-25. Evaluated: `hindsightai/hindsight` at `fc7ea87` (2026-12-23), version 1.4.1, MIT. Five read-only
source passes over a sparse clone of the code directories (307 MB tree, docs images left out), nothing of it
executed; the clone is `~/.scion-gate/scratch/hindsight-eval/src` on the reference host. Every claim below
about Hindsight is from its source, with the file named; what its README says and its code does are kept
apart, and so are the places where they disagree.

**Decision: keep Scion's own implementation; reuse four of Hindsight's concepts; defer any optional provider
until a host with the memory for it and a benchmark that measures tokens per accepted task exist.** Reasons
in section 8.

## 1. What Hindsight is

A Python service (FastAPI, `hindsight-api-slim`) over PostgreSQL with pgvector, with three operations:

- **retain**: the content is cut into 3,000-character chunks; one structured LLM call per chunk extracts facts
  (what/when/where/who/why, `world` or `experience`, entities, causal links); entities are resolved and
  temporal/semantic links made without a model (`engine/retain/orchestrator.py`, `fact_extraction.py`).
- **recall**: no LLM. Four arms — pgvector cosine search with a local embedder (`BAAI/bge-small-en-v1.5`, 384
  dims), PostgreSQL full-text (`ts_rank_cd`, not BM25 unless an extension is installed), a one-hop graph
  expansion over shared entities and kNN/causal links, and a temporal arm driven by a bundled 10 MB date
  model — fused with RRF (k = 60), reranked by a local cross-encoder (`hindsight-ai/hs-rerank-1`), boosted
  ±10 % for recency and time and ±5 % for proof count, cut to a token budget (4,096 by default)
  (`engine/search/*`, `engine/memories/pg/*`).
- **reflect**: a tool-calling LLM agent (5 iterations at the default budget, up to 20) that searches mental
  models, then observations, then recalls, and answers with citations. "Disposition" is three 1–5 traits
  (skepticism, literalism, empathy) that only shape the prompt (`engine/reflect/*`).

**Consolidation** runs after every retain: an LLM call per 8 facts judges each nearby *observation* as
unrelated / repeated / changed / ended; code turns the verdicts into create, update (in place, with history),
delete (duplicates only) and skip. Raw facts are never superseded by it, only stamped; they leave only by
manual invalidation (reversible), document deletion or re-ingestion, which also deletes the observations
built on them (`engine/consolidation/*`, `retain/fact_storage.py`). **Mental models** ("pages") are
reflect answers to a stored query, refreshed after consolidation, with a retraction pass when a cited fact
is deleted; their refresh prompts were observed at 30–90k tokens (`hindsight-system-evals/README.md`).

`confidence_score` exists in the schema and no code reads or writes it. There is no notion of a *verified*
fact: provenance is `document_id`, `chunk_id`, `source_memory_ids`, `proof_count`, tags and dates.

## 2. Operational facts that decide the integration question

| Topic | Finding (source) |
| --- | --- |
| Install | `hindsight-all` resolves 220 packages, 491 MB of wheels in the lock plus torch/torchvision (not sized there): about 0.57 GB to download, 1.3–1.8 GB on disk. `-slim` 198 packages, 333 MB, no pg0, no torch. `claude-agent-sdk` (104 MB) and `litellm` (52 MB) are in both. |
| Database | pgvector required (`migrations.py`); `pg0-embedded` 0.18.1 (33 MB wheel, macOS 14+) bundles PostgreSQL + pgvector, data in `~/.pg0/instances/<name>/data`, credentials `hindsight`/`hindsight`. Oracle 23ai also supported. |
| Models at first start | embedder ~130 MB, reranker `hs-rerank-1` (size not stated), both from Hugging Face; knowledge banks would add `google/embeddinggemma-2` (1.5 GB, 3.7 GB RSS) unless `KB_EMBEDDINGS_PROVIDER=text`. The date model ships in the wheel. |
| Local inference | retrieval is local by default; retain, consolidation and reflect need an LLM — any OpenAI-compatible server (`llama-server`), Ollama, LM Studio or a built-in llama.cpp (downloads a 3.5 GB Gemma 4 E2B GGUF). MPS is deliberately never used (a leak of ~20 GB was observed), so local torch models run on CPU on Apple Silicon. |
| Memory | docs: full API 0.8–1.0 GB idle, 1.2–1.5 GB under load, PostgreSQL 0.5–1 GB, FAQ "4 GB minimum, 8 GB recommended" — before any LLM. |
| LLM calls | retain: 1 per 3,000-character chunk (+ retries); recall: 0; consolidation: 1 per 8 facts, plus merge calls; reflect: 5–20; a page refresh: one reflect plus edits. |
| Security defaults | no authentication (`DefaultTenantExtension`), bind `0.0.0.0:8888` (daemon mode: `127.0.0.1`); the opt-in key is compared with `!=`; one key reaches every bank; secret/PII redaction (`memory_defense`, ~45 regexes) **off by default**; LLM traces with full prompts kept 1 day by default; `/metrics` unauthenticated. |
| Coding-agent capture | the `@vectorize-io/hindsight-coding-agents` hooks send transcripts **verbatim** (user and assistant text, the first 100 characters of each tool call including a Bash command line, notes up to 8,000 characters, git commit messages; full diffs opt-in); **no secret filtering in the capture path**; default destination `https://api.hindsight.ai`. |
| Instructions that persist | `create_directive` (any MCP caller) stores text that reflect's prompt marks "DIRECTIVES (MANDATORY) … follow them silently"; `update_bank` can set `mcp_server_instructions`, delivered to every later MCP session as server instructions. |
| Isolation | tenants by PostgreSQL schema; banks inside a schema by an application `bank_id` filter only; no row-level security or encryption code. |
| Benchmarks | LongMemEval/LoCoMo live in a separate repository (AMB) and are judged with Gemini there; the in-repo evals are small (19 recall cases, 35 retain cases, 6 coding tasks), conversational, LLM-judged, without confidence intervals, and none measures code correctness or tokens per accepted task. Variance is acknowledged in the README ("a single red run is noise"). |
| Docs vs code | the README calls the project MIT, two package READMEs Apache 2.0; the docs name a MiniLM reranker, the code `hs-rerank-1`; the docs give pg0 port 5555 under `~/.hindsight`, the code auto-assigns under `~/.pg0`; the embed README's 5-minute idle exit no longer exists. |

## 3. What Scion already has (P1)

| Need | Scion today | Measured |
| --- | --- | --- |
| Guidance for a task | `scion docs --task` (deterministic selective retrieval over the guide and the API index), `scion api search/show/platforms` | recall 57 / 64 / 68 of 92 needed names at 1,500 / 3,000 / 6,000 tokens vs 62 for the whole guide; with the local 7B model, retrieval scores the same as the full guide (9 of 24) at 13 % of its prompt tokens (`STABILITY_04_REPORT.md` §12) |
| Verified engineering knowledge | `ai/knowledge/0001–0033`: symptoms, wrong assumptions, root cause, reproduction, remediation, negative results, regression test, limitations; `scion knowledge search/show/validate` (keyword, offline, 260 KB) | 34 entries; a `resolved` entry needs a passing test receipt for the current commit (`receipts.rs`) |
| Unverified observations | `scion diagnose --save` → `~/.scion/incidents/` (never searched as knowledge); `scion knowledge draft` → `record` | kept apart by design (`incidents.rs`) |
| Proposed fixes | `scion knowledge evaluate`: a worktree of its own, the judges hashed first, tests must fail without and pass with | `proposal.rs` |
| Failure classification | `scion diagnose`: signature table, `framework.reentry`, `android.jni-export-missing`, origin (app / framework / dependency / toolchain) | 41 CLI tests |
| Agent surface | `scion mcp`: 23 tools, every file read through a `--root`-confined `Workspace`, the one writing tool refused under `--read-only` | `mcp.rs` |
| Synthesised overviews | `ARCHITECTURE.md`, `llms.txt`, `ai/SKILL.md` generated from the code (`scion docs --write`, `--guide`), checked by SCION013 | deterministic, no model |
| Agent cost | compact guide is the baseline; selective-fix − full = −35,854 input tokens per task, p = 0.10 (not significant); compact − full −83,144 (p 0.0009) | 80 Sonnet runs (§12) |

**Overlap:** retrieval of API facts and recipes (Scion's is deterministic and measured), knowledge with
provenance (Scion's is verified; Hindsight's is extracted), synthesised pages (Scion's are generated from
code, Hindsight's from reflect), an MCP surface (both). **Missing in Scion that Hindsight has:** episodic
memory of what an agent tried across sessions (failed attempts, handoffs), semantic similarity search over
free text, temporal and causal links between facts, automatic consolidation. **Must stay deterministic and
native:** everything on the path from a failure to a recorded fact (diagnose → incident → receipt → record →
evaluate), the API index, docs generation, the acceptance gates, `--root` confinement.

## 4. The provider interface, if one is ever wired (P2)

Designed, not implemented: a trait in `scion-cli` only (the shipped app never links it), one method set for
every provider, a deterministic fallback, and nothing automatic.

```text
MemoryProvider
  bank(project_fingerprint) -> BankId            one bank per project root hash; never shared across projects
  retain(bank, Item{kind, text, provenance, tags, sensitivity: Public}) -> Result<Ref, Unavailable>
  recall(bank, query, budget) -> Vec<Hit{text, provenance, tags, score}>   hits are evidence, never facts
  forget(bank, Ref) ; export(bank) ; health()
NullProvider: retain is a no-op, recall returns the knowledge search's results (deterministic fallback).
Ingestion: explicit only — `scion knowledge retain-episode` after a verified record, never a transcript.
Sensitivity: the item must pass Scion's own redaction (the same patterns as `scion diagnose --save` uses
for logs) before it leaves the process; signing assets, `.env`, keychain and token files are never read.
```

Hindsight would fit this through its REST API (`POST /v1/default/banks/{bank}/memories`, `…/recall`,
`…/reflect`, bank CRUD; OpenAPI 1.4.1 bundled under `skills/hindsight-docs/references/openapi.json`, no
`securitySchemes` declared, bearer key sent by the client). What would be turned off: directives, bank
instructions, `reflect` (a model answer is not evidence), session capture, the cloud default.

## 5. The learning loop (P3) and multi-agent memory (P4)

Observe → Retain → Recall → Diagnose → Propose → Reproduce → Test → Validate → Record maps onto what exists:
`scion diagnose` (observe, classify) → `--save` (retain an **incident**, unverified) → `knowledge search` and
`docs --task` (recall) → `knowledge draft` → a proposal evaluated in a worktree (propose, reproduce, test) →
`knowledge receipt` (validate) → `knowledge record` (record). A memory provider could add *recall of
episodes* between the first two steps — "this symptom was seen on 2026-12-24 and the linker theory was
wrong" — and nothing else. Hindsight's observations and pages would be **evidence of the incident kind**:
never promoted without a receipt, never cited as a cause. The seven distinctions the brief lists are already
fields of a knowledge entry (symptoms, incorrect initial assumptions, reproduction, remediations with
verification, negative results, superseded entries by version, and incidents for unverified observations),
and this cycle used every one of them (0032 keeps its own wrong theory on record).

For several agents on one project the open needs are continuity across sessions and handoffs, and not
re-investigating. This cycle's own evidence of that cost: the dangling `#[cfg]` of 0032 took a linker
theory, a keep-alive table and its removal before the attribute was found — an episode a memory would have
shortened only if a *previous* session had recorded the right diagnosis, which no system does for a new
defect. The cheap, deterministic version of episodic memory is already in place and was used all day: the
evidence folder, the knowledge entries and the session memory note; a shared bank adds value when agents
run in parallel on one project, which the 8 GB host cannot do with local inference anyway.

## 6. Resource-aware proof of concept (P5): checked, not run

Checked before installing anything:

| | Measured or from the lock |
| --- | --- |
| Download | ~0.57 GB packages (farm link 10–50 Mbps: 2–8 min) + ~130 MB embedder + the reranker + 33 MB pg0 |
| Disk | 1.3–1.8 GB unpacked + models + pg0 data; 44 GiB free, reserve 10 GiB: fits |
| Memory, Hindsight alone | 1.5–2.5 GB (API + pg0), before any LLM |
| Memory, the local LLM alone | the Qwen 7B Q3 server measured today: wired 6.0–6.4 GB of 8, swap 3.2–3.7 GB (`STABILITY_04_REPORT.md` §12) |
| Together on this host | over physical memory; the model benchmark alone already swapped |
| Battery at decision time | 29 %, discharging, no charger connected |

So retain/consolidate/reflect with the local model cannot be measured honestly on this Mac: the numbers
would be those of a swapping host. The install was therefore **not** performed (also a download on the farm
link and a flat battery), and no model was downloaded. What a proof of concept needs, in order: a host with
≥16 GB or a cloud LLM for extraction (tokens: one call per 3,000 characters retained, one per 8 facts
consolidated, 5–20 per reflect, 30–90k-token page refreshes), `HINDSIGHT_API_LLM_PROVIDER=openai` pointed
at `llama-server`, `EMBEDDINGS_PROVIDER=onnx` and `RERANKER_PROVIDER=onnx` (no torch), `KB_EMBEDDINGS_PROVIDER=text`,
`HF_HUB_OFFLINE=1` after the first start, `LLM_MAX_CONCURRENT=2`, `memory_defense` on, the daemon bound to
`127.0.0.1`, and the measurements the brief lists taken by the existing `model/run-condition.sh` sampler.

## 7. Controlled benchmark (P6): designed, not run

Arms A and B exist and were measured (§3). Arms C and D need a Hindsight bank populated with Scion's
engineering history (the 34 entries, the incident log, this cycle's evidence) and the same 24 items plus
the six historical defects of this cycle as tasks; the metric that decides is **tokens per accepted task**
including retain and consolidation tokens, with the same Qwen 7B and the same Sonnet harness as §12. A
conversational-memory score (LongMemEval) says nothing about this and will not be cited. The protocol is in
the evidence folder (`hindsight/benchmark-protocol.md`); it runs when §6's conditions are met.

## 8. Security and knowledge integrity (P7)

Retrieved memories are untrusted context: they are extracted by a model from text a model wrote, and
Hindsight stores them without a verification state. Specific findings that bar an unattended integration
as shipped: directives are injected as mandatory silent instructions and any MCP caller can create them;
bank-level MCP instructions can be set through `update_bank`; the capture hooks send transcripts and
command lines verbatim with redaction off by default; no authentication by default; one key reaches every
bank. Deletion is real (bank, document, memory; invalidation reversible) and backup/restore exist in the
admin CLI; LLM traces outlive the documents they came from. For Scion: memory content can never change a
gate, a policy or an owner decision, because those run from the repository's files and tests, not from a
prompt; the provider interface of §4 keeps it that way (recall returns evidence with provenance; nothing in
the record path reads a provider).

## 9. Decision (P8)

1. **Adopt as an optional provider — not now.** The host cannot run it beside the local model; a cloud LLM
   would spend tokens on every retain and consolidation before any task gains, and the capture defaults are
   unsafe for a repository with signing assets.
2. **Reuse concepts — yes, four:** observations distinct from facts (Scion: incidents distinct from entries;
   kept); proof counts and source ids (Scion: receipts; kept); retraction when a source is deleted (Scion:
   superseded entries by version; add the check that a superseding entry names what it supersedes —
   `knowledge validate` does not yet); explicit sensitivity before anything leaves the process (write the
   redaction the §4 interface requires into `scion diagnose --save` first, it is useful without any provider).
3. **Retain the existing implementation — yes**, with the measurements of §3 as the reason.
4. **Defer** the provider until a benchmark of §7 shows fewer tokens per accepted task, on a host with the
   memory for it.

Nothing was downloaded beyond the 100 MB source clone, nothing installed, nothing pushed.
