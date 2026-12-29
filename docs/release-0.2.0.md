# Spoolstep 0.2.0 local verification

## Scope and lineage

The starting checkout was clean on main at a784f3549450927bd7656dcd21999a51a8b3f73f (v0.1.0). No stashes or other worktrees were present. The tag contained the custom lexer, bounded parser, lexical compiler, recursive stack VM, checked arithmetic, heap, recorded I/O, undo and forward source visits. It passed nine tests and the intervals and triangular runs. A piped reverse-continue was rejected as unknown. The only other local branch, codex/reverse-continue at 9e011cd14b0a6d458528c1c5525c311257e4693a, added the reverse visit search and passed 15 tests. Neither revision offered historical seek, checkpoints or watchpoints.

The feature/checkpoint-replay-v0.2.0 branch descends from that existing commit. Commit 3ca640e supplied the implementation and tests for the measurements. During final qualification Rust 1.85.0 flagged two module constants referenced only by an anonymous compile-time assertion. Moving those calculations inside the assertion preserves the scratch limit and keeps warnings fatal. The package remains dependency-free and uses the original compiler, interpreter and undo representation. The opt-in policy, limits, failure model and correctness checks are in the [design](design.md).

## Local qualification

Apple M2, macOS 27.3 (26C62), aarch64-apple-darwin. Cargo and rustc 1.100.1, edition 2024. The declared minimum is Rust 1.85. Rust 1.89.0 was also available locally and passed the release tests. Rust 1.85.0 was unavailable on the local Mac. The hosted matrix checks it separately.

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | Passed |
| `cargo clippy --locked --all-targets -- -D warnings` | Passed |
| `cargo test --locked` | 31 passed |
| `cargo test --locked --release` | 31 passed |
| `cargo +1.89.0 test --locked --release` | 31 passed |
| `cargo build --locked --release` | Passed, Mach-O arm64 |
| `cargo doc --locked --no-deps` | Passed |
| `rustfmt --edition 2024 --check benchmarks/measure.rs` | Passed |
| `git diff --check` | Passed |

Each profile ran four unit tests, 14 CLI tests, seven replay tests and six existing VM integration tests. Zero failed, ignored or filtered. No doctests were defined. State comparisons include frame bases, instruction pointers, locals, pending operands, heap contents and accounting, result, transcript, input cursor and absolute counter. Visit flags are compared separately. Coverage includes both eviction thresholds, refills, rejected positions and insufficient replay allowance, counter exhaustion, injected replay failures, arithmetic and resource traps, shadowing, recursion, watches, source visits and execution limits. Tests are empirical checks.

## Native smoke tests

From the repository root, the following commands used the release binary.

~~~sh
target/release/spoolstep --version
target/release/spoolstep compile examples/intervals.spool
target/release/spoolstep run examples/intervals.spool --input 3,0,5,1,7,0,4
target/release/spoolstep run examples/triangular.spool --input 6
target/release/spoolstep run examples/replay.spool --input 500
target/release/spoolstep debug examples/replay.spool --input 500 --checkpoints
~~~

Version was 0.2.0. Intervals emitted 5, 7 and 9 with result 9. Triangular emitted and returned 21. Replay emitted 45050, 80100, 105150, 120200 and 125250 with result 125250. Both scripted debugger sessions in the [README](../README.md) ran through pipes. At halt the replay example retained 14 checkpoints (4,984 logical bytes) and 4,096 undo records (805,216 bytes). The seek from 14,062 to 3,500 reproduced the original locals, cells and transcript. Seeking from zero back to halt replayed 750 instructions without duplicating terminal emissions. Reverse watches restored n from 499 to 500 and cell @0:0 from 998 to 500.

Binary SHA-256 for this local build was `f949d53eb72af13badcb6f10172504b5292ee246dfaefdfa4afd600c3d217880`. Rebuilds may differ. See the [benchmark report](../benchmarks/README.md) for inputs, commands, measurements and regressions.

## Hosted release checks

The local measurements above describe the candidate. The [Verify workflow](https://github.com/orivstelq/spoolstep/actions/workflows/verify.yml) runs the qualification commands on macOS ARM64 and Ubuntu x86-64 with Rust 1.85.0 and stable. Each job builds and installs the CLI, verifies the architecture and version, checks SHA-256 digests and runs scripted sessions against an extracted archive. The official archives come from the stable jobs on the merged revision. See the [release](https://github.com/orivstelq/spoolstep/releases/tag/v0.2.0) for the final checksums. Each archive includes COMMIT and TOOLCHAIN to identify its build.

The Linux build targets glibc on Ubuntu 24.04. Older distributions, Windows and other architectures are unverified. The native builds have no distribution signing or notarization qualification.

## Local candidate storage

Free space measured 61.54 GB initially and about 61.37 GB during final verification. Both readings were below the 80 GB warning threshold and above the 40 GB stop threshold. The local build directory accounts for most of the increase. No unrelated cleanup, service calls, paid sessions, remote writes, releases or deployments were needed. Additional external spend was $0.00 for this work. Account statements were not inspected.
