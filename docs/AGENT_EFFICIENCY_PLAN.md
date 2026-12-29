# Agent efficiency: measurements and plan

2026-12-23. What 72 agent sessions cost, where the tokens went, and what to change first.
Steps 1, 2, 4 and 5 of [section 8](#8-order-of-work) are implemented. **No agent session has been run with them,
so no saving is claimed.**

Only the 72 sessions are measurements of agents. The retrieval figures are offline recall. The local
model section has no results, because no model was run.

## 1. The comparison

Six tasks, four kinds of guidance, three repetitions: 18 sessions per arm, `claude-sonnet-5-5`,
Claude Code 2.1.301.

- **bare**: no guide
- **guided**: the full `SKILL.md`, 48 KB
- **compact**: a shorter guide
- **proposed**: a short guide with references that are opened on demand

| Mean per session | bare | guided | compact | proposed |
| --- | ---: | ---: | ---: | ---: |
| Accepted, original check | 18/18 | 17/18 | 18/18 | 18/18 |
| Accepted, corrected check | 18/18 | 18/18 | 18/18 | 18/18 |
| Input tokens | 280,851 | 314,556 | 251,417 | 240,375 |
| Output tokens | 3,760 | 3,043 | 3,306 | 3,298 |
| Cost | $0.121 | $0.122 | $0.109 | $0.095 |
| Input per accepted task, original | 280,851 | 333,059 | 251,417 | 240,375 |
| Input per accepted task, corrected | 280,851 | 314,556 | 251,417 | 240,375 |
| Failed builds | 3.6 | 1.5 | 2.4 | 1.6 |
| Debugging iterations | 2.7 | 2.3 | 2.3 | 1.7 |
| Tool calls | 12.7 | 8.6 | 9.8 | 9.3 |

**The corrected check.** `signup-form` failed one correct app because the check counted text that was
hidden from the user. It now counts visible text only. All 72 saved apps were scored again with it, in
a separate folder, and one result changed. The original results are kept unmodified.

**What the data supports:**

- Compact used 20% less input than guided and proposed 24% less. **Neither difference is significant**
  (p = 0.18 each, Holm-corrected; 95% intervals −37 to +4% and −46 to +6%).
- Of 54 further comparisons, one survives correction: guided made fewer tool calls than bare.
- Three sessions stalled on long searches. Without them, bare averages 284,904 input tokens and compact
  234,687; the other two arms do not change.
- With every arm at 18 of 18, these tasks cannot show that a shorter guide is as good on harder work.
- Compact and proposed were written after an earlier round on the same six tasks, so they may be fitted
  to them.

## 2. Where the tokens went

Request totals and prices are exact. The split between sources is estimated.

| Share of input tokens | bare | guided | compact | proposed |
| --- | ---: | ---: | ---: | ---: |
| Agent's own system prompt and tool list | 67% | 38% | 55% | 55% |
| Guide and references | 0% | 45% | 19% | 21% |
| `AGENTS.md`, skill list, tool names | 0% | 6% | 9% | 9% |
| App source | 10% | 3% | 5% | 4% |
| Agent's own earlier output | 7% | 3% | 5% | 4% |
| `scion api` | 10% | 1% | 2% | 3% |
| Compiler and tests | 2% | 2% | 3% | 2% |
| `scion check`, `scion verify` | 2% | 1% | 1% | 1% |
| Task prompt, other tools, framework source | 2% | 1% | 1% | 1% |

- **Repeated context is 87% of input and 21% of cost**, because a cached read costs a fortieth of new
  input, nearly all of which is written to the cache at twice the uncached price. Loading something for the first time costs far more than carrying it.
- 39% of input was spent while the last build or test was failing. Some of that is unavoidable: one
  task starts with a broken app.
- Context was never compacted. No session read `llms.txt` or called the MCP server.

| Avoidable cost | Sessions |
| --- | ---: |
| `sed -i` without `''`, which macOS rejects | 47 of 72 |
| The template's counter test left in place after the screen changed | 38 of 72 |
| An unquoted `*` that zsh refused | 35 of 72 |
| A test written with field names that do not exist | 13 of 72, none of them in proposed |

The full guide itself costs about 101,000 more tokens and $0.036 per session than a compact one would
at the same number of requests.

## 3. The 50, 75 and 90% targets

Relative to the full guide. This is arithmetic from the recorded sessions, not a result.

| Cut in input | Needs | Sessions that reached it |
| --- | --- | ---: |
| 50% | about 6 requests | 6 of 72 |
| 75% | at most 4 requests | 0; the best was 69% |
| 90% | **not reachable** | 0 |

Every session starts with a request of about 17,900 tokens, of which about 15,100 belong to the agent
and not to Scion. Two such requests already exceed the 90% target. For cost, 50% is reachable with a
warm cache; 75% and 90% are not at the present length of the answers.

## 4. Open-source tools

ripgrep, tree-sitter, ast-grep, SCIP, rust-analyzer, Graphify, model2vec, semble, rtk and rustdoc JSON
were run on Scion's own source; the others were judged from published evidence. A tool that shortens
search results or command output works on the smallest part of the tokens.

| Group | Tools | Verdict | Reason |
| --- | --- | --- | --- |
| Caching | Provider prompt caching | **Keep** | Already on; 95% of input is cached |
| Search | ripgrep | **Keep** | No index, 0.03 s over `crates/` |
| API truth | rustdoc JSON | **Prototype in CI** | Could cross-check `scion api`; unstable format, saves no tokens |
| Parsers | tree-sitter, ast-grep | Reject | Found 20 of 25 known callers, ripgrep all 25: they miss calls inside macros |
| Language servers | rust-analyzer, Serena | Reject for app agents | 15 of 25 callers, 2.6 GB at its peak here |
| Precise index | SCIP | Defer | 25 of 25 callers, but 124 s and 3.6 GB for each refresh over four targets |
| Code graphs | aider repo map, RepoGraph, CodeGraph, codebase-memory-mcp, graphify | Reject | Independent results are neutral or worse; app projects are small |
| Vector and text search | tantivy, SQLite FTS5, fastembed, sqlite-vec, semble, ck, colgrep | Reject | Small semantic models run here, but found no more than word matching |
| Output reducers | rtk, Headroom, LLMLingua, SWE-Pruner | Reject | Compiler and test output is at most 1.9% of input. rtk also dropped failing test names, and its standard build links BUSL-1.1 code |
| Packers and hosted docs | repomix, context7, claude-context | Reject | Add context, or send queries to a service |
| Licence | context-mode, GitNexus, jcodemunch-mcp | Reject | Not open source, or non-commercial only |

## 5. Retrieval

`scion docs --task` (MCP: `scion_context`) extends `scion docs`. There is no second knowledge system,
index file, model or network. [SCION_INTELLIGENCE.md](SCION_INTELLIGENCE.md#scion-docs---task) describes it.

It was scored offline on the API names each task needs. One author wrote the tasks, the expected names
and the synonyms.

| Names found | 1,500 tokens | 3,000 tokens | 6,000 tokens | Tasks |
| --- | ---: | ---: | ---: | --- |
| `scion docs --task`, first run | 57 of 92 | 64 | 68 | 14 new tasks, written first |
| Prototype | 33 of 92 | 38 | 52 | the same |
| `scion docs --task`, second check | 15 of 29 | 19 | 20 | 8 more tasks, written before the last tuning |
| Prototype | 10 of 29 | 16 | 18 | the same |
| `scion docs --task`, tuned on them | 101 of 110 | 105 | 106 | the prototype's 13 tasks |
| Prototype, tuned on them | 90 of 110 | 97 | 101 | the same |

- The full guide, about 22,400 tokens, contains 62 of the 92 names, 23 of the 29 and 102 of the 110.
- After the first 14 tasks were used for tuning, the result on them rose to 78 of 92 at 3,000 tokens. That
  is no longer a held-out figure.
- Few listed names are ones the task needed: 62 of 744 on the first run at 3,000 tokens. The
  prototype lists fewer names at that budget, 35 of 368.
- All five requests for something Scion does not have were answered as such.
- Answers averaged about 2,500 tokens at a budget of 3,000, and none went over.
- A question takes about 5 ms in a running MCP server. The first one, and each command, takes about 0.4 s in an unoptimised build.

**This is recall, not a token saving.** Keep it only if live sessions show the same acceptance with
fewer requests and lower cost.

What the MCP server sends, in the same estimate:

| | Before | After |
| --- | ---: | ---: |
| The list of tools: 27, then 28 with `scion_context` (390) | 4,798 | 4,974 |
| A `search` with many matches | 18,774 | 4,230 |
| `scion_context` for a signup form | | 4,895 |

`search` now returns 50 matches unless asked for more, and says when there are more. Every result is
sent twice, as text and as structured data, for clients that read only one. That is why 2,500 tokens
of context measure 4,895. Whether a client passes both to the model depends on the client.

| Technique | Verdict |
| --- | --- |
| Short core with references opened on demand | Adopt first |
| Advice attached to a specific error | Adopt, in `scion diagnose` |
| API registry, symbol lookup, removing duplicates | Extend what exists |
| Compact tool responses | Exists; `search` was the one large answer left |
| Dependency graphs, incremental index, AST search, content-addressed store | Reject: no measurable gain |

## 6. Local models

**Not evaluated.** The benchmark is ready: 24 items, three in each of eight categories, scored without
a model as judge. Its 16 tests pass against a fake server.

- The only model on this machine is an 8B general model at 2 bits. It would test the benchmark, not
  what a local coding model can do.
- Useful models need a download, which has not been approved. The suggested set is 11.5 GB; one 7B
  coding model is 3.8 GB.
- By estimate, 1B to 4B models fit this 8 GB Mac at 4 bits and a 7B model only at 3 bits. The full
  guide needs a 16k context.
- "Pyre" was not found here, and it is not clear which project is meant.

Nothing in Scion needs cloud inference: `api`, `docs`, `knowledge`, `diagnose`, `check` and `verify`
are deterministic and work offline.

## 7. Learning from failures, under control

Scion has verified knowledge entries, failure diagnosis and tests that keep entries well-formed.
Nothing records an incident or changes code by itself, and that stays so.

| Step | Change | Done when |
| --- | --- | --- |
| 1 | Mask more kinds of secret; refuse a draft that contains one | A planted secret of each kind never reaches a report |
| 2 | `superseded_by` on a root cause | Search ranks the replacement first |
| 3 | Test receipts tied to a commit | An entry cannot be resolved by a test that did not run |
| 4 | A fingerprint for each failure | The same failure from two folders matches |
| 5 | `scion diagnose --save`, off by default | Two runs make one record; search never returns it |
| 6 | Proposals in their own worktree, judged by files hashed beforehand | A proposal that touches its judge is rejected |

Part of step 1 is done in this milestone: `diagnose` masks more secret names and quoted values, and a
project file can no longer replace a bundled entry.

Limits that do not move: a person approves every merge; a proposal cannot edit acceptance tests, SCION
rules, lint settings, CI or the knowledge base; evaluation runs from the base commit; a rejected
experiment is kept.

## 8. Order of work

| # | Work | Accept if |
| --- | --- | --- |
| 1, done | Guide: use the Edit tool or `sed -i ''`; replace the template's test along with its screen; quote globs | Those failures disappear in the next round |
| 2, done | Split `SKILL.md` into a core of about 12 KB and references one level deep | No loss of acceptance, lower cost |
| 3 | At least 15 new tasks in random order, with the metric and test fixed beforehand | 45 to 50 pairs, enough for the differences seen here |
| 4, done | Put the ten most used API names in the core | Fewer API lookups |
| 5, built, not tested with agents | `scion docs --task`, tested against the split guide | Same acceptance, fewer requests and lower cost |
| 6 | Advice for `E0609` and wrong test fields in `scion diagnose` | Fewer repeated failures |
| 7 | Roadmap steps 1 to 3 of section 7 | As listed there |

Drop step 5 if step 4 does as well on uncommon tasks.
