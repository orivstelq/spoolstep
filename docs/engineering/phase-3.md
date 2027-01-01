# Phase 3 engineering handoff

Local candidate **0.3.0-rc.1**, run `phase3-20270101T043308Z`.

## Starting point and scope

The checkout is `orivstelq/spoolstep`, branch `main`, with one worktree. HEAD and the audited v0.2.0 tag both resolve to `9fb9497980021a71575a460ff528646c97df15d8`. The remote is unchanged. The actual starting point included the uncommitted Phase 1 and Phase 2 implementations. Its 77-file SHA-256 manifest has digest `1de4a923623d39e9b5ec574c9121890dcb672d94639c023f43ac089c1ffde197`. The previous Phase 2 patch checksum was verified. All 43 baseline native tests passed before editing.

Phase 3 adds a local pre-release version and isolated adapters. It reuses the public deterministic session, observation and portable recipe APIs. VM and compiler identifiers remain v1. A new `Session::last_store_position()` observation returns the most recent retained store with its completed step, function, PC, instruction and value change. An expired observation is unavailable. It changes neither execution nor fingerprint. The dependency-free core still builds without default features. The optional native adapters use pinned serde, serde_json and self_cell, with the latter enabling a session owned alongside its compiled program. All are already used in the cumulative implementation. Notices accompany the core, adapter, VSIX and web distribution.

## From the consumer to the editor

The standalone [consumer](../../consumer/README.md) uses the public API from the locally packaged crate. Its Cargo manifest and lockfile are exercised in a freshly staged directory outside the checkout. Nine valid orders match an independent i128 host oracle and three invalid inputs are rejected. Currency units are integer cents. The oracle checks zero, tier boundaries, member eligibility, rounding and checked overflow. The failing equality condition has a single deliberate correction from `>` to `>=`.

| Observation | Expected | Observed |
| --- | ---: | ---: |
| Input tape | `10000,901,0` | `10000,901,0` |
| First qualification local | 1 | 0 |
| Discount cents | 450 | 0 |
| Return cents | 10451 | 10901 |

Both consumer and CI export the same bytes at the first divergent store, step **10**, main line **6**, PC **9**. State SHA-256 is `30e9205c2cb4ba15e66c2f2dd78234b2db560b3514c6f9291e1981f583a0c5a7`. A separate installed CLI reports `verified_match`. The production browser imported the actual CI file and located the same step and line. VS Code 1.151.1 on Apple silicon launched the installed VSIX, read the frame's `qualifies` value, verified the fingerprint and coordinate, stepped back and stepped forward to the original store. `web/src/landing.html` also verifies the checked-in synthetic recipe through the real worker and links to the debugger. The browser never fetches a user's local recipe from a remote service.

The suite schema `spoolstep-suite-1` bounds cases, source and recipe sizes, input count and aggregate instruction work. Its JSON report exposes assertion details and canonical integer strings. Paths resolve within the suite directory. Exit values are 0 success, 1 assertion/divergence, 2 invalid configuration, 3 trap, 4 incomplete and 5 incompatible replay. The wrapper stores the status, log and report before returning the original exit. Export defaults to none. Full and redacted exports require explicit policy and output directory. A redacted sample omits source and tape and opens as view-only. The inactive workflow example has contents-read permissions, pinned actions, ten-minute timeout and three-day retention.

The separate DAP executable speaks bounded framed JSON over stdio. It uses a reader thread and bounded channel with cooperative execution slices. Explicit source visits and bytecode stepping use the shared session and expose actual positions. Continue and reverse continue honor breakpoint visits and value-changing watches. Read-only expressions, bounded paging and stale-reference invalidation keep inspection predictable. Halt remains reversible. No launch path invokes arbitrary shell commands. See the [editor guide](../editor.md) for exact supported requests, expression grammar, stepping and installation. Protocol decisions were checked against the [DAP specification](https://microsoft.github.io/debug-adapter-protocol/specification), the [DAP overview](https://microsoft.github.io/debug-adapter-protocol/overview), and the [VS Code debugger guide](https://code.visualstudio.com/api/extension-guides/debugger-extension).

## Reproduction

Run locally from the project root. Use an environment with pinned Cargo dependencies, the wasm32-unknown-unknown target, Node and the browser dependencies described in the web guide. The full command performs clean builds and benchmarks, so use the storage guard and run without concurrent benchmarks. It writes a new ignored evidence directory. Real editor testing requires an installed `code` executable.

```sh
bash ci/verify-phase3.sh
```

Individual workflows:

```sh
cargo package --locked --offline --allow-dirty --no-verify
sample=$(bash consumer/stage.sh target/package/spoolstep-0.3.0-rc.1.crate)
cargo run --offline --locked --manifest-path "$sample/Cargo.toml" -- --export "$sample/decision.json"
cargo build --release --locked
target/release/spoolstep validate "$sample/decision.json"
cargo build --release --locked --manifest-path adapters/native/Cargo.toml
suite="$PWD/adapters/native/target/release/spoolstep-suite"
wrapper="$PWD/ci/run-suite.sh"
(cd "$sample" && SPOOLSTEP_SUITE="$suite" bash "$wrapper" ci-pass.json pass none)
(cd "$sample" && SPOOLSTEP_SUITE="$suite" bash "$wrapper" ci-fail.json fail full)
# The failing command intentionally returns 1. Its artifact is fail/artifacts/case-001.json.
node web/build.mjs
node web/serve.mjs
node editor/package.mjs
```

To reproduce the two clean native, adapter, consumer, VSIX and static builds separately, use `bash ci/rehearse-phase3.sh .phase3/new-rehearsal`. Use a fresh output directory and adequate free space. The archived audited source is obtained with `git archive`, so the working branch and existing release stay intact. Native rollback is performed using a separate installation root. The same root is populated with the packaged candidate, replaced with the archived v0.2.0 package, checked with the triangular example, then returned to the candidate.

## Qualification matrix

Paths below are relative to the ignored `.phase3/` evidence directory unless otherwise noted. The final results combine the cumulative run and the specific protocol retry. The original status and failure remain available.

| Criterion | Status | Evidence |
| --- | --- | --- |
| Starting identity, ancestry, worktree and Phase 2 contracts | PASS | `baseline/{head.txt,worktrees.txt,manifest.sha256,snapshot-id.txt,native-tests.log}` |
| Separate packaged Rust consumer and public API, own manifest and lock | PASS | `consumer/run.log`, `rehearsal/round-{a,b}/build.log`, staged independent locations |
| Independent oracle, exact boundaries, rounding/overflow and input rejection | PASS | Nine valid cases and three rejected orders in `consumer/run.log` |
| First wrong decision, correction, same consumer/CI recipe | PASS | `consumer/decision.json`, `verify-qualified/same-failure.log`, `ci-fail/report.json` |
| Native, browser and editor reopen actual exported failure | PASS | `verify-qualified/replay.log`, `browser-handoff.log`, `vscode/host-report.json` |
| Explicit bounded CI suite, expected and observed integers/coordinates, status distinctions | PASS | `verify-qualified/adapter-tests.log`, `suite-corpus.log`, `ci-fail/report.json` |
| Corrected run, failure propagation, default no export and redacted export | PASS | `verify-qualified/ci-{pass,fail,redacted}/`, wrapper status 0/1/1, `adapter-tests.log` |
| Provider-neutral reproduction and inactive pinned example workflow | PASS | `ci/run-suite.sh`, `ci/examples/spoolstep-suite.yml`, actual outside-checkout run |
| DAP capabilities, initialization/configuration, breakpoints, thread/stack/scope/variable requests | PASS | `protocol-retry.log`, `vscode/host-report.json` |
| Source and bytecode stepping, recursive frames, same-line loops, reverse and data watches | PASS | `verify-qualified/protocol-retry.log` (7 tests) |
| Exact i64, paged inspection, aliases/cycles, read-only evaluation, stale handles, traps, eviction, cooperative pause and disconnect | PASS | `verify-qualified/protocol-retry.log`, adapter unit tests |
| Local VSIX build, installation/reinstallation and real editor extension host | PASS | `verify-qualified/editor-{package,install,reinstall,host}.log`, `vscode/host-report.json` |
| Frozen CLI, evaluator parity, stable debug/release and core-only tests | PASS | `verify-qualified/phase2/native/status.tsv`, 44 default per profile, 40 core-only |
| Stable fmt, Clippy, doc, release build, dependency-free core tree, installed CLI/archive and original examples | PASS | `verify-qualified/phase2/native/status.tsv`, native archive smoke |
| Native adapter fmt, Clippy, tests, release build and consumer fmt/Clippy | PASS | `verify-qualified/adapter-*.log`, `consumer/{fmt,clippy}.log` |
| Browser engine, Wasm build and shared corpus with signed extremes, aliasing, overflow, tape and checkpoints | PASS | `verify-qualified/phase2/status.tsv`, `browser-handoff.log`, the protocol tests |
| Swapped-bucket demonstration, exact matching output and different heap destinations | PASS | `verify-qualified/phase2/web-tests.log`, prior Phase 2 native demo |
| Chromium and WebKit production tests, keyboard, responsive layout, touch and offline path | PASS | `verify-qualified/phase2/web-tests.log`, 9 passed, 1 skipped |
| Accessible interactive landing and actual artifact import | PASS | `verify-qualified/browser-handoff.log`, `browser-handoff/landing-verified.png`, `shipping-ci-investigation.png` |
| Firefox browser launch | BLOCKED | Firefox 162.0 cached binary cannot create its profile folder. Error retained in `phase2/web-tests.log`. |
| Native Safari, desktop browser-menu zoom and Windows | NOT RUN | No claim of validation on these surfaces |
| Rust stable 1.100.1 checks and installed Rust 1.89 release/core adapter tests | PASS | `baseline/toolchain.txt`, `verify-qualified/{phase2,adapter-rust-1.89.log}` |
| Rust 1.85.0 exact toolchain | NOT RUN | Unavailable in local toolchain inventory. Declared MSRV retained, pending direct verification. |
| Historical benchmark recompute and predeclared five-pair native method | PASS | `historical-recompute.txt`, `native-paired/summary.json`, raw paired logs |
| Browser cold start, worker seek, cancel, render, memory and DAP round trips | PASS | `verify-qualified/phase2/performance/browser-performance.json`, `editor/dap-performance.json` |
| Two clean snapshots, matching source and functional results, notices and outputs | PASS | `rehearsal/source-manifest.sha256`, both artifact manifests and build logs |
| Byte-identical adapter executables and VSIX | FAIL | `rehearsal/manifest-diff.txt` contains three mismatches |
| Apple silicon clean native installs, rollback and reinstall | PASS | `rehearsal/rollback.txt`, `round-a/build.log` |
| Linux x86-64 native and editor qualification | NOT RUN | No native Linux host was available |
| README, release notes, replay reference, novice walkthrough, editor guide, PR draft and adoption exercise | PASS | Checked-in docs and prepared static site |
| Independent adoption exercise and review | NOT RUN | Synthetic authored sample. No external participants. |
| Phase-only reversible patch and reconstructed snapshot | PASS | `phase-3.patch`, `patch.sha256`, `patch-reconstruction.log` |
| Hosted job, package publication, signing, marketplace or public deployment | NOT RUN | Local engineering scope, no authorization for external actions |

The cumulative run first returned exit 1 from the protocol test. A copied shipping-coordinate assertion had inadvertently been placed in the unrelated infinite-loop test. Removing that assertion restored all seven checks, including the expected shipping coordinates and the eviction/pause/disconnect checks. The original `protocol.log` and `status.tsv` retain the failure. The subsequent `protocol-retry.log` and `protocol-retry.exit` are the isolated rerun. The whole cumulative script was not rerun after the test-only correction. Initial adapter compilation also exposed duplicate handler names. The initial Clippy run identified unnecessary unwrap, formatting and clone operations. Those diagnostics and successful replacement checks are retained. The intentionally faulty shipping rule remains as a synthetic fixture with a separately corrected rule.

## Measurements

Historical interleaved candidate/checkpoint forward medians (M instructions/sec) are loop 40.421/39.407, heap 38.550/35.594 and calls 30.958/30.256. Those reconstruct decreases of 2.51%, 7.67% and 2.27%. The predeclared [paired method](../benchmark-method.md) compares five adjacent alternating process pairs against the audited baseline. None met the triage threshold of a median 10% forward/reverse decrease, 20% seek increase, or 25% RSS increase, with at least four degraded pairs.

| Native workload | Immediate forward / reverse paired change | Checkpoint forward / reverse paired change |
| --- | ---: | ---: |
| Loop | -1.47% / -0.50% | -0.22% / +1.96% |
| Heap | -4.39% / -1.19% | -0.77% / -0.07% |
| Calls | -3.66% / -3.57% | -0.88% / +1.17% |

Checkpoint seek median paired changes were approximately -0.97%, -0.96%, and -0.13% respectively. Raw per-pair rates, compile time, seek time and process RSS are in `native-paired/summary.json` and the per-process logs. These are local native microbenchmarks.

Browser production worker measurements used Chromium 160.0.8195.19. Times are milliseconds and include worker message scheduling as appropriate. Seek distances are 1, 512 and 1,023 instructions, with all reported replay distances equal to the requested distance. Capacity is the Wasm memory buffer size. Each workload plateaued across eight two-session cycles.

| Workload | Cold / module / compile | 65,536 instructions | Seeks (1 / 512 / 1,023) | Cancel | Click/render / synchronous render | Forward / repeated capacity bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Loop | 6.8 / 2.5 / 0.2 | 1180.8 | 0.3 / 0.3 / 0.3 | 5.4 | 68.66 / 0.5 | 2,228,224 / 3,145,728 |
| Heap | 7.6 / 3.0 / 0.2 | 1274.4 | 0.1 / 0.1 / 0.1 | 4.7 | 67.83 / 0.6 | 8,060,928 / 9,568,256 |
| Calls | 6.7 / 2.3 / 0.2 | 1250.2 | 0.4 / 0.3 / 0.4 | 5.6 | 68.05 / 0.7 | 2,228,224 / 3,014,656 |

The later DAP protocol run measured 1.96 ms cold launch and 0.032 ms median stdio state round trip (30 samples). The real editor host probe verifies functionality separately. Browser wall-clock, Wasm capacity and native RSS describe different measurements.

Clean round A sizes (bytes) were native CLI 938,688, packaged crate 101,108, DAP 1,121,952, suite 973,904, VSIX 459,925, Wasm 447,149 and static distribution 597,566. The subsequently formatted and locally qualified static Wasm was 447,229 bytes. The installed final VSIX was 459,641 bytes.

## Packaging and release verdict

Two external clean snapshots contained the same 125 source files byte for byte, recorded in `rehearsal/source-manifest.sha256`. Both produced and installed the packaged native CLI, ran the independent consumer, built the DAP/suite and VSIX, and verified the freshly built static Wasm recipe. The crate, native CLI, semantic reports, consumer/CI artifacts, all static distribution files and license notices matched their SHA-256 hashes between builds. The DAP and suite Mach-O UUIDs and private symbol disambiguators differed, as did the corresponding VSIX checksum. The VSIX member comparison found only its embedded adapter binary differed. Printable strings matched. The evidence suggests path-sensitive compiler/linker identity and layout despite path remapping. These three artifacts have functional qualification and lack byte-identical reproduction. Compare `rehearsal/manifest-diff.txt`, `dap-symbols-{a,b}.txt` and `dap-strings-{a,b}.txt`.

The clean rehearsals preceded later formatting, the archive source-manifest metadata and smoke refinements, the cumulative runner, and the protocol-test correction. `rehearsal/source-comparison.txt` lists the later file differences. The final cumulative checks exercised the subsequent runtime and distribution, with the protocol test corrected and rerun. The complete final source including this report has its own patch manifest. The native package records the Git base and the dirty candidate's source manifest digest separately. No previous archive was replaced.

| Verdict | Status | Scope |
| --- | --- | --- |
| Language correctness | PASS | Stable local tests, independent evaluator and frozen cases |
| Portability | BLOCKED | Exact MSRV and Linux unqualified, Firefox launch blocked |
| Consumer integration | PASS | Independently staged authored Rust application |
| CI handoff | PASS | Provider-neutral local execution and actual failure export |
| Editor | PASS | Automated protocol plus real Apple silicon VS Code host |
| Browser | PASS | Chromium and WebKit, with Firefox limitation recorded separately |
| Artifacts | FAIL | Clean functional builds pass, adapter/VSIX reproducibility unresolved |
| User validation | NOT RUN | No independent adoption or review |
| Publishing | NOT RUN | No hosted or external release actions |

**Decision:** keep 0.3.0-rc.1 as a local release candidate. Hold publication. Before publishing, resolve or explicitly accept the adapter reproducibility differences, verify the exact minimum Rust toolchain and the intended Linux distribution, and assess the Firefox blocker. Prepare the local [adoption exercise](../adoption-exercise.md) for independent validation. The [release notes](../release-0.3.0-rc.1.md) and [PR description](phase-3-pr.md) are ready for review.

Remaining approvals, each specific to the intended destination and artifact:

- Commit the reviewed cumulative source and push the branch to the configured repository.
- Open a pull request and authorize hosted CI, including the Linux/MSRV matrix and example workflow if desired.
- Create a release tag and GitHub release, including approved artifacts, checksums and any signing.
- Publish the crate to the intended registry, the VSIX to the chosen marketplace, or the static site to its approved host, each separately.
- Share the external adoption exercise or failure artifacts with a named external reviewer, with the export policy confirmed.

None of these actions was performed.

## Raw evidence and reversible handoff

Evidence is ignored under `.phase3/`. Prior `.phase1/` and `.phase2/` evidence remains intact.

| Evidence | Contents |
| --- | --- |
| `run-id.txt`, `baseline/`, `start/`, `commands.txt` | Run and start identity, exact source snapshot, environment, original tests, commands and first failures |
| `consumer/`, `ci-{pass,fail,redacted}/` | Initial independent execution, explicit export and native replay verification |
| `verify-qualified/` | Per-command logs and statuses, nested Phase 1/2 test reports, native archive, suite results, browser handoff screenshots, installed VSIX and actual isolated editor host report |
| `native-paired/`, `historical-recompute.txt` | Historical medians and predeclared paired raw measurements |
| `rehearsal/`, `dap-symbols-*.txt`, `dap-strings-*.txt` | Clean artifact checksums, snapshot comparison, binary difference and rollback |
| `phase-3.patch`, `patch.sha256`, `patch-reconstruction.log`, `changed-files.tsv`, `final-source.sha256` | Full reversible delta including new files, independent forward/reverse validation and final source manifest |

The patch applies to the recorded 77-file Phase 2 working tree. It excludes evidence and build artifacts. The isolated validation reconstructs the candidate and checks each file against its original bytes and executable mode, then reverses the patch and rechecks the recorded starting manifest. The user's Git index is preserved.

### Changed-file inventory

| Paths | Purpose |
| --- | --- |
| `Cargo.toml`, `Cargo.lock`, `.gitignore`, `src/session.rs`, `tests/session.rs` | Local RC, scope, ignored evidence, additive retained last-store observation |
| `adapters/native/` | Pinned optional native DAP and suite runner, tests |
| `consumer/` | Standalone packaged application, oracle, corrected/faulty rules and suites, stage and guide |
| `tests/fixtures/{phase3/,corpus.json,recipes/shipping-*.json}` | Shared corpus and full/redacted synthetic recipes |
| `ci/{run-suite.sh,examples/,package.sh,rehearse-phase3.sh,verify-phase3.sh}` | Provider-neutral failure handoff, clean qualification and packaging |
| `editor/` | Thin extension, language grammar, VSIX packaging, protocol client and actual host test |
| `web/engine/{Cargo.lock,src/lib.rs}`, `web/src/`, `web/build.mjs`, `web/package.json`, `web/tests/phase3-handoff.mjs` | Shared operation view, accessible landing, synthetic artifact links and end-to-end browser handoff |
| `benchmarks/phase3-pair.py`, `docs/benchmark-method.md` | Paired native methodology, runner and measurements |
| `README.md`, `CHANGELOG.md`, `docs/design.md`, `docs/editor.md`, `docs/adoption-exercise.md`, `docs/release-0.3.0-rc.1.md`, `docs/engineering/phase-3*.md` | Audience-specific installation and cumulative handoff |

The exact path/status list is in `changed-files.tsv`. Tooling was macOS 27.3 arm64, Rust 1.100.1 stable and 1.89.0, Node 26.15.0, npm 11.21.3, Chromium 160.0.8195.19, WebKit 27.2 and VS Code 1.151.1. Initial `dev-storage` reported 45.36 GB free (42.25 GiB). At final handoff free space was approximately 42 GB (39 GiB), below the 80 GB warning and close to the 40 GB decimal stop threshold. Heavy qualification was completed in sequence and no further clean builds were started. No destructive cleanup occurred. Additional spend was **$0.00**. The branch remains local, uncommitted and unpublished.
