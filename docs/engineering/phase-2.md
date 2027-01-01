# Phase 2 engineering handoff

Run `phase2-20270101T035545Z`. The working branch is `main` at `9fb9497980021a71575a460ff528646c97df15d8` (`v0.2.0`). The configured origin is `orivstelq/spoolstep`. The local branch and remote-tracking ref point at the audited tag. The starting tree included the complete uncommitted Phase 1 implementation and its existing evidence. Its 52-file content manifest has SHA-256 `406e493cc45ae728c04f88ffbfe03052d6651a1a1255d658cd3a324bec200951`. The Phase 1 patch digest was `37f4b7bd38a768d82f6e982aefc159f3397353bf6ea31d946bbf8df1a94f33da`. Phase 1's 41 native tests passed before Phase 2 changes. The starting tree and its manifest were copied into `.phase2/start/` and `.phase2/baseline/` before editing.

## Architecture and changed contracts

The browser contains no execution implementation in JavaScript. The dedicated worker loads the existing Rust compiler, reversible VM and `session::Session` through a separate `web/engine` Rust crate compiled for `wasm32-unknown-unknown`. The native core continues to support `--no-default-features` without third-party dependencies. The browser crate has a separate lockfile, sharing the same portable adapter versions and adding `self_cell` 1.2.2 for safe ownership of the compiled program and its borrowed session. Its Apache-2.0 license is included in `web/THIRD-PARTY.txt`. The static build uses Node standard-library APIs. Playwright 1.66.0 is a pinned development-only dependency, licensed Apache-2.0. Its browser revisions match the installed browser cache. The stable wasm target was added to the existing Rust toolchain because the adapter requires it. No new system service or database was installed.

`Session::begin` and `Session::poll` add cooperative command cursors to the core. Slices share an instruction and replay allowance and preserve reverse source-visit search state. The existing `Session::execute` uses the same implementation with the entire command allowance. `InstructionEvent` observes successful forward instructions and their optional stores, including same-value stores. The source visit marker is computed before the instruction, and a trap produces no event. Unit tests compare sliced and synchronous reverse searches and test event integrity. Callers serialize active commands, controls and edits.

The worker exchanges bounded JSON messages through an explicit WebAssembly request/response buffer ABI capped at 2 MiB. Every command message and reply carries a source revision and request ID, and state-specific messages carry an active session ID. A newer revision cancels the previous committed prefix and the UI ignores replies for an obsolete revision. Cooperative cancellation preserves committed state. Hard termination discards worker memory, and recovery uses a saved recipe verified in a fresh worker. A command runs at most 256 forward or reverse instructions per poll. Seek and checkpoint refill are atomic operations with the Phase 1 replay bounds. The host caps command budgets at one million instructions and replay at 32,768 instructions.

State inspectors page bytecode, locals, heap objects and cells, operands, input and transcript at most 128 entries per request. Values cross the boundary as exact signed decimal integer strings or typed ID references. Heap views show reference links that open the corresponding object, so aliases and cycles are finite to display. Session identity and movement revision tag every inspection page. The UI updates the current source visit, bytecode, frames, locally retained bounds, checkpoint positions and evicted regions. Editor changes clear stale projections. Breakpoints, watches, reverse search, cancellation, input position and result are exposed through explicit controls, keyboard shortcuts and mobile inspection tabs.

## Portable import and export

Browser imports use `portable::prepare` to validate schema, compiler and semantics identifiers, source and input hashes and declared budgets. The adapter stages a fresh session, replays in bounded slices and compares the actual terminal record and all selected canonical fingerprints. A match installs that session. Incompatible, missing-source, missing-input, budget, divergence and redacted outcomes are labeled. A user may supply missing payloads from the editor explicitly. Failed and cancelled imports leave the prior session committed.

Export preview describes whether source and input are included, the terminal kind, step and serialized byte count. Downloads are explicit local file actions. A halt or trap uses the natural terminal record. A selected live state uses an instruction-budget stop, with an entry breakpoint for step zero. Compatibility fixtures and actual browser-exported recipes are validated by the native CLI. Version 1 continues to exclude arbitrary interactive watch or command histories. The [browser guide](../../web/README.md) and [recipe format](../replay-recipe.md) document this behavior.

## Real identical-output investigation

The original `examples/intervals.spool` and the separate `examples/intervals-flipped.spool` run the same tape `3,0,5,1,7,0,4`. The latter changes the call to `post(buckets, 1 - bucket, change)`. Native and WebAssembly tests compare real VM states and output. Both emit `[5, 7, 9]` and return 9. The original completes 111 instructions with heap `[9, 7]`, and the flipped version completes 117 with heap `[7, 9]`.

Each heap write event is keyed by function name, static heap-store ordinal and dynamic occurrence number. A changed source line or site count marks a pair ambiguous. Unpaired occurrences are unmatched. Instruction positions are recorded separately for navigation within their own binaries. The first comparable `post` occurrence targets `@0[0]` at step 27 in the original and `@0[1]` at step 29 in the flipped run. Both replace 0 with 5. The caller line visit begins at step 13 in both variants. Jumping to the current write and rewinding to the argument computation uses these actual positions.

A session retains up to 4,096 observed heap write events as a bounded high-water prefix alongside the VM's independent bounded history. Re-execution of a known deterministic prefix retains one identity per occurrence. The latest observed endpoint summary retains the actual complete transcript and result and the first object's first 32 cells. This allows comparison of completed endpoints during an earlier-state investigation. The last-write query selects the most recent write to a specified object and cell at or before the current step within retained history. Missing evidence outside the retained range or truncated event window is explicitly unknown. Observed events with inaccessible live state display that limitation and disable their jump. Origin locations point to the caller's full source-line visit, which may precede multiple argument instructions. Corresponding occurrences provide bounded evidence and do not establish program equivalence.

## Build, launch and reproduce

```sh
rustup target add wasm32-unknown-unknown --toolchain stable
npm --prefix web ci --ignore-scripts --no-audit --no-fund
npm --prefix web run build
PORT=48327 BASE_PATH=/spoolstep/ npm --prefix web run serve
```

Open `http://127.0.0.1:48327/spoolstep/`. The deployable static files are in `web/dist/`. The source, script, module, worker and fixture references are relative. There is no runtime backend or private program content in route parameters. The offline option explicitly registers a service worker for static application assets only. Refresh starts a clean session.

One-command local qualification, using the pinned local dependency cache and matching browser binaries:

```sh
bash ci/verify-phase2.sh
```

The script runs Phase 1's native checks, isolated CLI installation, release/archive smoke tests, then adapter formatter, Clippy, native tests, static production build, Node/CLI/Wasm parity and browser tests, browser measurements and git diff check. It evaluates 1.85.0 if installed, with the existing 1.89.0 as an additional locally available toolchain. Each command and result gets a separate log.

The reproducible walkthrough and benchmark entry points are:

```sh
node web/tests/measure.mjs
node web/tests/walkthrough.mjs
```

The walkthrough drives the production browser, from the comparison to the wrong cell, last-write lookup, caller visit and local export. It records an actual browser WebM session and its downloaded recipe in `.phase2/walkthrough/`. The captured 98.8-second session was trimmed to the 90-second MP4 by skipping its two-second opening and retaining the complete final export segment. The installed native CLI validated the downloaded recipe at step 13.

```sh
ffmpeg -ss 2 -i .phase2/walkthrough/spoolstep-walkthrough.webm -t 90 -map 0:v:0 -an -c:v libx264 -preset ultrafast -crf 24 -pix_fmt yuv420p -movflags +faststart .phase2/walkthrough/spoolstep-90-second.mp4
```

## Measured results

| Workload | Cold worker / module ms | Compile ms | 65,536 steps ms | Warm seek 1 / 512 / 1,023 ms | Cancel ms | Click to render / snapshot render ms | Wasm bytes after forward / repeated cycle |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Loop | 9.9 / 3.0 | 0.2 | 1352.0 | 0.2 / 0.4 / 0.3 | 5.2 | 68.2 / 0.6 | 2,228,224 / 3,145,728 |
| Heap | 5.9 / 2.1 | 0.1 | 1422.4 | 0.2 / 0.3 / 0.4 | 2.0 | 68.6 / 0.7 | 8,060,928 / 9,568,256 |
| Call | 6.1 / 2.2 | 0.2 | 1405.2 | 0.4 / 0.4 / 0.9 | 0.5 | 68.0 / 0.6 | 2,228,224 / 3,014,656 |

Every seek reported exactly the requested replay distance. Capacity plateaued at the final repeated-cycle value for all eight rounds in each workload. Production browser module size was 446,293 bytes. The final run used Chromium 160.0.8195.19 and WebKit 27.2. Cached Firefox reports 162.0 from its version command, but launches failed before navigation with a profile-folder error. The browser suite retained those failures. Chromium and WebKit passed the production workflow, and both mobile touch drill-down and Chromium's actual pinch scale 2 were exercised. The effective 200% layout was checked at 720 CSS px from a 1,440 px desktop viewport. Desktop browser-menu zoom was not directly exercised.

Benchmarks use Chromium on the native Apple silicon host. Cold time covers worker creation and module loading; compile and seek times are message wall times. The 65,536-instruction workloads include cooperative scheduling overhead. Linear-memory capacity is the size of the Wasm memory buffer, independent of resident process memory. The repeated-session experiment retains one prior session and replaces it across eight compile/4,096-step cycles. Browser memory figures measure capacity rather than RSS. The UI click-to-render measurement includes automation and worker round-trip time; synchronous render measures the main snapshot projection only. The tests use synthetic input and source, and the performance log retains the sample values without comparing them to historical native throughput.

## Acceptance matrix

| Criterion | Status | Evidence |
| --- | --- | --- |
| Verify identity, ancestry, actual Phase 1 starting tree and prior key acceptance | PASS | `baseline/manifest.sha256`, `snapshot-id.txt`, `native-tests.log`, Phase 1 handoff and evidence |
| Isolated Wasm adapter, pinned static build and dependency/license inventory | PASS | Separate `web/engine/Cargo.lock`, `web/package-lock.json`, `web/THIRD-PARTY.txt`, `verify-qualified/web-build.log`, `dependency-licenses.txt` |
| Typed views, paging, alias/cycle-safe object inspection and exact integer strings | PASS | `web/tests/engine.test.mjs`, browser heap drill-down and native golden-fixture tests |
| Worker session, request and revision identifiers, message bounds, small execution slices | PASS | `web/src/worker.js`, `bridge.js`, `web/engine/src/lib.rs`, `tests/session.rs`, browser stale-message test |
| Cooperative cancellation, finite infinite-loop budget, hard-stop recovery and distinction from completed execution | PASS | Wasm cancellation tests, browser cancellation and edit-during-run tests, explicit terminate control and verified reopen path |
| Editable source, diagnostics, synchronized bytecode, breakpoints, frames, locals, stack, heap, input and output | PASS | Browser production tests, `verify-final/browser/desktop-debugger.png`, `wrong-cell.png`, unchanged-store UI assertions |
| History and checkpoints, reverse search, undo/seek, exact retained range and evicted regions | PASS | Native replay and session tests, Wasm history eviction tests, browser checkpoint jumps and rapid seeks |
| Local examples and empty editor, file/drop zone, recipe preview/import/export, redaction, offline | PASS | `web/src/index.html`, local file tests, browser export and redaction tests, explicit offline shell test |
| Exact original/flipped transcripts, return and differing heap cells | PASS | `native-demo/intervals-state.txt`, `intervals-flipped-state.txt`, `verify-final/browser/chromium-comparison.png`, Wasm test |
| Typed occurrence alignment, unmatched/ambiguous events, prior/replacement values, write and index jumps, bounded last-write lookup | PASS | `web/tests/engine.test.mjs`, `verify-final/browser/wrong-cell.png`, walkthrough recipe and video |
| Native/actual WebAssembly state fingerprint, trap, i64 boundaries, aliases, watches, seek and rewind parity | PASS | Five Node/Wasm parity tests in `verify-final/tests.log`, verified golden recipes and native CLI invocation |
| Source revision edits during execution, cancellation, stale callbacks, invalid/incompatible/incomplete recipes and clean reload | PASS | Browser and engine test logs in `verify-final/tests.log` |
| Chromium and WebKit production build under static subpath, keyboard traversal, focus, 320–1920 px layouts, touch, theme, reduced-motion styles | PASS | `verify-final/tests.log`, desktop/mobile screenshots, source stylesheet and offline touch test |
| Chromium actual 200% pinch and effective 200% layout | PASS | `verify-final/browser/chromium-pinch-200-percent.png`, `effective-200-percent-width.png`, scale assertion |
| Firefox production navigation | BLOCKED | Firefox 162.0 cached binary failed to launch with profile-folder error on normal, isolated TMPDIR and persistent-profile attempts. Final browser test retains launch error and marks the test skipped. |
| Desktop browser-menu zoom | NOT RUN | Effective CSS viewport and actual Chromium pinch were qualified instead |
| Browser loop/heap/call cold load, compile, warm seek, render, cancel, memory and repeated-session measurement | PASS | `verify-final/performance/browser-performance.json` and `measure.log` |
| Reproducible screenshots, launch command and 90-second walkthrough | PASS | `web/tests/walkthrough.mjs`, `walkthrough/spoolstep-90-second.mp4` (90.000 s), verified `investigation-replay.json`, `verify-final/browser/` |
| Stable native fmt, Clippy, debug/release tests, docs, build and installed CLI/archive smoke | PASS | `verify-qualified/native/status.tsv`; 43 tests per native default profile, 39 core-only tests |
| Stable adapter fmt, Clippy, native and production Wasm checks, static build | PASS | `verify-qualified/status.tsv`, two adapter native tests, `verify-ui-final/clippy.log`, final `verify-final/` web tests and build |
| Native and web adapter test support on installed Rust 1.89 | PASS | `verify-qualified/native/rust-1.89-tests.log` (43 release tests), `web-rust-1.89.log` (two adapter tests) |
| Rust 1.85.0 local verification | NOT RUN | Toolchain unavailable. Root CI retains the 1.85.0 matrix. Adapter declares the same minimum. |
| Linux, hosted tests, publication or deployment | NOT RUN | Local-only scope, static files prepared in `web/dist/` |
| Reversible phase-only patch and reconstruction against uncommitted Phase 1 snapshot | PASS | `phase-2.patch`, `patch.sha256`, `patch-reconstruction.log` |
| Disk, evidence, local-only operation and spend | PASS | Initial `dev-storage` warning, final df and evidence inventory, $0 additional spend |


## Evidence index

All raw evidence remains under ignored `.phase2/`. The earlier `.phase1/` evidence and source changes are preserved. `run-id.txt`, `baseline/` and `commands.txt` identify the working tree, source digest, commands, tool versions, pre-edit acceptance and first failures. `web-build*.log`, `core-slicing-tests.log`, `engine-tests.log`, `browser-tests.log`, and `performance/` contain intermediate and measured results. `browser-tests/` contains screenshots and a browser-exported recipe. `walkthrough/` contains the video and downloaded replay. `verify-qualified/` contains the complete native and adapter qualification, with per-command logs and status results. `verify-ui-final/` and `verify-final/` contain repeated browser checks after UI fixes and final formatting. `native-demo/` records both actual native variants. `phase-2.patch`, `patch.sha256` and `patch-reconstruction.log` record the offline delta and validated reconstruction against the saved starting snapshot.

## Changed-file inventory

| Files | Purpose |
| --- | --- |
| `src/session.rs`, `tests/session.rs` | Resumable core command cursor and committed observation events, reverse-search and event coverage |
| `examples/intervals-flipped.spool` | Real wrong-destination variant of the released example |
| `web/engine/{Cargo.toml,Cargo.lock,src/lib.rs}` | Isolated Wasm adapter, bounds, typed views, comparison, import and export |
| `web/src/{index.html,styles.css,app.js,bridge.js,worker.js,sw.js,manifest.webmanifest,icon.svg}` | Browser editor, controls, inspector, comparison, worker and optional offline shell |
| `web/{package.json,package-lock.json,build.mjs,serve.mjs,.gitignore,THIRD-PARTY.txt,README.md}` | Pinned static build and test tooling, local server and dependency notices |
| `web/tests/{engine.test.mjs,browser.test.mjs,measure.mjs,walkthrough.mjs}` | Native/Wasm parity, production browser tests, measurements, actual walkthrough |
| `ci/verify-phase2.sh`, `.gitignore`, `README.md`, `docs/design.md`, `docs/engineering/phase-2.md` | Local qualification, ignored evidence, architecture and handoff |

## Limits and prerequisites for Phase 3

The current adapter reports views from a running single-threaded Wasm session. The command cursor is synchronous within each small slice. Hard worker termination requires recipe-based recovery. The browser's retained event window and VM history limits are independent. The comparison aligns observed occurrences and flags ambiguous sites when source mappings or store counts change. More advanced semantic alignment and source-expression mapping may require additional compiler metadata in a future phase. Recipe v1 reconstructs deterministic state from source and tape and cannot capture arbitrary debugger command sequences. A selected position past the portable one-million-step limit cannot be exported as a verified v1 recipe.

The next phase can consume the typed `Session` command and observer API, the browser worker protocol and the existing versioned recipes. The static build can be served from an arbitrary relative base path. A publication, hosted execution or independent review remains outside this local qualification.

Initial `dev-storage` reported 46.29 GB (43.11 GiB) free. Final free space was approximately 45.38 GB (42.26 GiB), which is below the 80 GB warning threshold and above the 40 GB stop threshold. The root build directory was approximately 617 MiB, the browser adapter build directory 267 MiB, and the static browser build approximately 616 KiB. Raw evidence was approximately 30 MiB before patch capture. No unrelated cleanup was performed. Additional spend was $0.00. The working checkout remains local and uncommitted. No commits, pushes, PRs, hosted jobs, publication, deployments, external data uploads or changes to user accounts were performed.
