# Phase 1 engineering handoff

Run identifier `phase1-20270101T034240Z`. Local checkout `main`, starting commit `9fb9497980021a71575a460ff528646c97df15d8` (`v0.2.0`). The configured origin is `orivstelq/spoolstep`. The local branch and `origin/main` tracking ref pointed at that commit. The tag and starting tree matched, the worktree was clean, there were no untracked source files or stashes, and this was the only worktree. The phase is a working-tree change with an offline reproducible patch.

## Architecture and contracts

- `session::Session` owns a borrowed compiled program's `Machine`, active source breakpoints, local/heap watches, and visit bypass. `Action`, `Limits`, `Stop`, `StopKind` and `ReplayError` model execution and navigation directly. The terminal parses text and renders session results. Existing `Machine::seek`, `Machine::refill_history`, instructions and source language remain compatible.
- `StopId` combines process-local session identity and a committed movement revision. Inspection handles address a frame depth within that revision. They become stale as soon as execution moves, even when revisiting a previously observed instruction. Slot watches still match all function activations. `last_store` includes same-value stores. `last_change` includes only value-changing stores. Cancellation is cooperative between instructions and bounded refills. A failed seek preserves committed state, retention, visit bypass and inspection handles.
- VM limits remain unchanged. Default debugger undo is 4,096 instructions. The library maximum is 16,384. Checkpoints remain opt-in, at 1,024-step intervals, with a 32-snapshot and 16 MiB logical cap. Replay scratch and debugger replay work have independent bounds. A trap does not advance the counter. Logical bytes use populated native Rust storage and do not measure process RSS.
- Portable replay is an isolated optional feature (`portable-replay`, enabled for the default CLI). The `portable` adapter uses pinned serde 1.0.230 and serde_json 1.0.157 for bounded, typed JSON, and sha2 0.10.9 for cross-platform SHA-256. The VM/compiler/session use the standard library. The lockfile pins all transitive versions. Cargo metadata reports a Rust minimum no higher than 1.85 for dependencies declaring one. The [license notices](../third-party-licenses.txt) include the selected MIT license texts and Unicode-3.0 terms for unicode-ident. `cargo tree --locked --no-default-features` contains only spoolstep.
- Recipes version schema, semantics and compiler independently. They include exact source or a digest, the signed input tape, independent terminal metadata and ordered samples of canonical state bytes. Imports validate resource limits and both payload digests before compiling. An optional callback can receive a live reconstructed session only after verification succeeds. See the [format and limits](../replay-recipe.md) and the [embedding example](../../examples/embed.rs).

## Baseline and measured results

The audited baseline passed all 31 tests with no failing assertions. Original example results were triangle `21`, intervals `5, 7, 9` then result `9`, and replay `45050, 80100, 105150, 120200, 125250` then result `125250`. The recorded trap with tape `2,0,5,1` occurred at line 12 and step 41 with cursor 4 and transcript `[5]`. A reverse search restored line 11, step 39, cursor 3 and transcript `[5]`. Repeated forward execution reproduced the same trap. Watch stops included main slot 1 changing from 500 to 499 and reversing to 500, and cell 0 changing from 500 to 998 and reversing to 500.

The candidate's five scripted terminal outputs match the baseline byte for byte. The initial replay input 500 completed 14,062 instructions, retaining 4,096 undo records (805,216 logical bytes) and 14 checkpoints (4,984 logical bytes) at halt on this host. Step 3,500 was restored from checkpoint 3,072 by 428 replayed instructions. Its state includes n = 376, slot = 0, heap cells `[27218, 27156]`, input cursor 1 and transcript `[45050]`. Independent native probes linked against the audited and candidate core libraries printed identical complete states at zero, 1,023, 1,024, 1,025, 3,500, 4,095, 4,096, 4,097 and halt, and proved exact state restoration at 3,500. The full states include frame operand bases, all locals, operands and heap accounting. The v1 fingerprint at step 3,500 is `9e993caf64112e31560e87b89653649ef834bcc287337ca7a736e1b1a94853c1`.

Five checkpoint-enabled benchmark processes per workload ran sequentially on the native Apple silicon host with stable Rust 1.100.1 using the existing driver. The table reports medians and the largest measured peak RSS across the five samples. Rates are million instructions/s, times are ns and sizes are bytes. These measurements are observational, taken on a shared host without a concurrent interleaved baseline, so performance changes remain unverified.

| Workload | Forward | Reverse | Seek ns | Replay | Checkpoint bytes | Undo bytes | Peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Loop | 38.091 | 86.469 | 22,006 | 46.486 | 7,536 | 791,104 | 4,112,384 |
| Heap | 34.682 | 80.433 | 25,983 | 39.372 | 2,106,656 | 802,768 | 7,061,504 |
| Calls | 29.344 | 73.543 | 28,950 | 35.337 | 60,640 | 811,440 | 3,948,544 |

## Independent evaluator

`src/evaluator_tests.rs` shares parsing and the public value representation. It evaluates the parsed syntax tree using lexical maps, recursive function calls, independent i128 arithmetic and direct array objects, without executing compiler instructions or calling VM operations. It compares results, input consumption, transcript, heap and runtime fault messages. The evaluator supports the current expression and statement syntax for valid, bounded programs. It deliberately excludes invalid-source diagnostics, instruction counts, source visits and VM resource limits other than call depth and local array/index checks. The existing VM suites test those separately. The oracle uses a hard evaluation-fuel bound and each generated VM trace stays below 4,096 steps.

Sixteen recorded seeds (1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233, 377, 610, 987, 1597) generate small recursive programs with arithmetic, branches, loops, aliasing, reads, emits and unchanged stores. Twelve fixed boundary programs cover signed limits, truncating division/remainder, recursion, array bounds, input depletion and signed overflow. Assertions include seed and source on failure. All generated cases passed. The fixed boundary programs and trap fixture serve as retained regression cases. Full state and fingerprint comparisons additionally exercise instruction-by-instruction undo and redo.

## Reproduction and local verification

From the repository root with the locked dependencies available, run:

~~~sh
bash ci/verify-phase1.sh
~~~

The command runs checks sequentially, installs the CLI to an isolated evidence directory, validates the compatibility fixtures and exercises the native archive without uploading it. It records each command, exit status and complete output. Reproduce the principal recipe commands independently:

~~~sh
cargo build --release --locked
target/release/spoolstep record examples/replay.spool --input 500 --checkpoints --sample 3500 --preview
target/release/spoolstep record examples/replay.spool --input 500 --checkpoints --sample 3500 --output .phase1/reproduction.json
target/release/spoolstep validate .phase1/reproduction.json
target/release/spoolstep validate .phase1/reproduction.json --input 501
target/release/spoolstep reopen .phase1/reproduction.json --debug <<'EOF2'
seek 3500
state
heap @0
io
quit
EOF2
cargo run --locked --no-default-features --example embed
sh benchmarks/run.sh phase1 --cfg checkpoints
~~~

The mismatch command returns nonzero with status `divergence`. The recipe export refuses an existing output path. Use a new file name for each recording. The integration test `recorded_recipe_reopens_in_fresh_process_from_unrelated_directory` copies a recipe into a distinct temporary directory, removes the original directory, and starts fresh CLI processes for validate, reopen, debugger seek, and altered-source and altered-tape tests.

## Acceptance matrix

| Criterion | Status | Evidence |
| --- | --- | --- |
| Repository identity, ancestry, clean initial worktree, original docs and fixtures preserved | PASS | `.phase1/baseline/source.txt`, `branches.txt`, `worktrees.txt`, `tracked.txt`, historical Git tree |
| Original interfaces, baseline tests and example output | PASS | `.phase1/baseline/public-api.txt`, `tests.log`, `triangular.txt`, `intervals.txt`, `comparison/results.txt` |
| Exact trap, source visits, watches, full states and 14,062/3,500/428/125250 reproduction | PASS | `baseline/trap.txt`, `watches.txt`, `replay.txt`, `full-state.txt` and corresponding `comparison/` files |
| Undo, checkpoint count/spacing/logical-byte bounds, eviction and no-step trap | PASS | Existing `tests/replay.rs` and `tests/reversible.rs`, `tests/session.rs` and checkpoint measurement log |
| Reusable typed session, step/back/continue/reverse/seek, stop kinds, watches and source visits | PASS | `src/session.rs`, `tests/session.rs`, original CLI integration tests |
| Stable stop identities and activation-scoped inspection, same-value stores, failed seek atomicity and separate replay allowance | PASS | `tests/session.rs`, VM fault-injection and replay tests |
| Cooperative cancellation | PASS | `cancellation_budget_trap_and_history_are_distinct`, bounded synchronous refill contract |
| Versioned portable record, validate, reopen, JSON result, redaction, preview and bounded parse | PASS | `tests/portable_replay.rs`, compatibility fixtures, installed CLI verification logs |
| Exact source/tape compatibility, canonical i64/u64 strings and state fingerprints, terminal/trap separation | PASS | `src/portable.rs`, `docs/replay-recipe.md`, `replay-v1.json`, `trap-v1.json` |
| Fresh-process replay, changed source/tape mismatch, missing material, incompatible versions, host budgets | PASS | `tests/portable_replay.rs` |
| Independent evaluator and generated seeds, recursive aliases and overflow/traps | PASS | `src/evaluator_tests.rs`, fixed boundary and seeded evaluator tests |
| Checkpoint and undo boundaries 1,023/1,024/1,025 and 4,095/4,096/4,097, count/byte eviction, failed refill | PASS | `tests/session.rs`, `tests/replay.rs` and golden v1 samples |
| Stable formatter, Clippy with warnings denied, debug/release tests, docs, release build, diff check | PASS | `.phase1/verify-qualified/status.tsv` and per-command logs (41 tests in each profile) |
| Core-only tests, Clippy, dependency tree and embedding example | PASS | `verify-qualified/core-tests.log` (37 tests), `core-clippy.log`, `core-tree.log`, `embed.log` |
| Installed CLI and native package smoke | PASS | `verify-qualified/cli-*.log`, `package.log` and earlier byte-exact comparison |
| Rust 1.85.0 verification | NOT RUN | Toolchain unavailable locally. Existing workflow retains 1.85.0 matrix |
| Additional installed Rust 1.89.0 release tests | PASS | `verify-qualified/rust-1.89-tests.log` (41 tests) |
| Linux and hosted checks | NOT RUN | Local-only scope. CI workflow prepared for both feature modes |
| Dependency pin/license review | PASS | `Cargo.lock`, `docs/third-party-licenses.txt`, `.phase1/dependency-licenses.txt` |
| Reversible patch and snapshot reconstruction | PASS | `.phase1/phase-1.patch`, `patch-reconstruction.log`, `patch.sha256` |
| Additional spend and local-only operation | PASS | $0 incremental spend, no paid services or remote writes |

## Evidence and changed files

Raw evidence resides in the ignored local `.phase1/` directory. `run-id.txt`, `run-source.txt`, `baseline/` and `commands.txt` identify the source, tool versions, branch and worktrees, command inputs, first results and failure notes. `comparison/` preserves byte comparisons and full-state comparisons, `benchmark-checkpoints.log` retains all benchmark samples, and `dependency-licenses.txt` records Cargo metadata. `verify-final/` contains initial verification. `verify-qualified/` contains final per-command `.command`, `.log` and `status.tsv` records. `phase-1.patch` is a binary-capable offline patch and `patch-reconstruction.log` records applying it to a fresh archive of the starting commit, comparing intended bytes, and reversing it. Raw logs, cache artifacts and generated local recipes are excluded from the patch.

| Files | Purpose |
| --- | --- |
| `src/session.rs`, `src/lib.rs`, `src/vm.rs`, `src/vm/replay.rs`, `src/main.rs` | Typed core controls, inspection, typed replay errors, CLI delegation |
| `src/portable.rs`, `src/replay_cli.rs`, `Cargo.toml`, `Cargo.lock` | Optional recipe adapter, canonical hashing, CLI and pinned dependencies |
| `src/evaluator_tests.rs`, `tests/session.rs`, `tests/portable_replay.rs` | Independent oracle, session contracts, fresh-process and malformed import tests |
| `tests/fixtures/recipe-trap.spool`, `tests/fixtures/recipes/{replay-v1,trap-v1}.json` | Compatibility fixtures |
| `examples/embed.rs`, `README.md`, `docs/design.md`, `docs/replay-recipe.md`, `docs/third-party-licenses.txt`, `docs/engineering/phase-1.md` | Embedding, schema, license and engineering handoff |
| `ci/verify-phase1.sh`, `ci/package.sh`, `.github/workflows/verify.yml`, `.gitignore`, `benchmarks/run.sh`, `benchmarks/README.md` | Local verification, packaged fixture smoke, core feature checks and native benchmark compatibility |

## Limitations and next phase

Portable recipes capture a forward execution from initial state to halt, trap, first breakpoint or budget, with selected state fingerprints. Arbitrary terminal command histories, watched stops, snapshot payloads and watch configuration are outside recipe v1. The reopened debugger reconstructs history by executing the verified source and tape. The host cancellation callback does not interrupt a checkpoint restore already in progress. The verification scope covers deterministic Spoolstep execution. Recipe-author authentication is outside v1. Logical checkpoint retention can vary by platform due to native type sizes. Canonical fingerprints use fixed-width encodings.

Rust 1.85.0 and Linux remain unverified locally. The next phase can use `Session::execute`, `state`, `frame_handle`, `history_range` and typed `StopKind` with the core feature disabled, or opt into `portable::verify`/`reopen` for recipe interchange. It should continue to version incompatible semantics and compiler mappings, preserve golden fixtures, and test clients against typed API results. No release, adoption or independent review is claimed.

Initial free disk space was 46.94 GB (43.72 GiB), below the 80 GB warning threshold and above the 40 GB stop threshold. Builds and benchmarks ran sequentially and storage remained above the stop threshold. Final free disk space was approximately 46.49 GB (43.30 GiB). The build directory occupied approximately 478 MiB and local evidence about 8.4 MiB before patch capture. Only the current checkout, its ignored evidence and native toolchain/build caches were used. No commits, pushes, PRs, hosted jobs, deployments, external data uploads or account changes were performed. Additional spend was $0.00.
