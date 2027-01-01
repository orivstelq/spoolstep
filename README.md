# Spoolstep

**Spoolstep 0.3.0** adds browser investigation, portable replay, CI and editor workflows. See the [release qualification](docs/release-0.3.0.md).

Spoolstep compiles a small language to stack bytecode and runs it in a reversible terminal debugger. Step backward over a function return, a heap write, or an emitted value, then repeat the instruction against the same recorded input.

## Install and run

Download the archive for your platform and its matching `.sha256` file from the [v0.3.0 release](https://github.com/orivstelq/spoolstep/releases/tag/v0.3.0) once published. Use `aarch64-apple-darwin` for Apple silicon or `x86_64-unknown-linux-gnu` for x86-64 Linux with glibc. The native archives include the examples. No distribution signing or notarization is claimed.

From the download directory, set the target for your platform and verify the archive before extraction.

~~~sh
target=aarch64-apple-darwin  # or x86_64-unknown-linux-gnu
name=spoolstep-0.3.0-$target
shasum -a 256 -c "$name.tar.gz.sha256" &&
  tar -xzf "$name.tar.gz" &&
  cd "$name" &&
  shasum -a 256 -c SHA256SUMS &&
  ./spoolstep --version
~~~

Run `./spoolstep run examples/triangular.spool --input 6` from the extracted directory. Use `./spoolstep` in place of `cargo run --quiet --locked --` in the examples below.

To build from source, use Rust 1.85 or later. The VM and debugger session have no third-party dependencies. The default CLI also enables the optional portable replay adapter.

~~~sh
git clone --branch v0.3.0 https://github.com/orivstelq/spoolstep.git
cd spoolstep
cargo install --locked --path .
spoolstep run examples/intervals.spool --input 3,0,5,1,7,0,4
~~~

The example reads three adjustments against two buckets. It emits 5, 7, and 9, then returns 9. Use compile followed by the source path to see the bytecode and the instruction's source line.

~~~sh
spoolstep debug examples/intervals.spool --input 3,0,5,1,7,0,4
~~~

~~~text
break 13
continue
state
heap @0
delete 13
continue
io
back 500
continue
io
quit
~~~

The breakpoint pauses at the first adjustment. The state and heap commands show the current frame, locals and cells. After the program halts, io shows the transcript and input cursor. Rewinding then resuming yields the same result and transcript.

## Return to an earlier breakpoint

`reverse-continue [N]` skips the current visit and rewinds to the start of the nearest earlier visit to any active breakpoint. You can set a breakpoint after the program has run. Use `continue` to run forward through that visit.

Try this from the repository root to revisit the first of two adjustments.

~~~sh
cargo run --quiet --locked -- debug examples/intervals.spool --input 2,0,5,1,7 <<'EOF'
break 11
continue
continue
io
reverse-continue
io
continue
io
quit
EOF
~~~

The second stop on line 11 is at step 39 with transcript `[5]`. Reversing takes you back to step 9, before the first bucket read, with transcript `[]`. Continuing reaches step 39 again with transcript `[5]`.

By default the search uses all retained history. A positive `N` limits how many instructions it can undo. If no match is found, the debugger stays where the search stopped and reports the instruction limit or history exhaustion. With no breakpoints or watches, it leaves the machine untouched.

## Seek beyond the undo window

Enable checkpoints at session start. This example runs 14,062 instructions and then seeks back 10,562, past the 4,096-record undo window.

~~~sh
cargo run --quiet --locked -- debug examples/replay.spool --input 500 --checkpoints <<'EOF'
step 3500
state
heap @0
io
continue
history
checkpoints
seek 3500
state
heap @0
io
seek 0
io
seek 14062
io
quit
EOF
~~~

At both inspections of step 3,500, n is 376, slot is 0, the cells are [27218, 27156] and the transcript is [45050]. The second inspection follows 428 instructions of silent replay from checkpoint 3,072. Step zero has an empty transcript and no consumed input. The final return yields 125250.

| Command | Behavior |
|---|---|
| `history` | Current step, inclusive seek range, undo and checkpoint counts and logical bytes |
| `checkpoints` | Retained steps and sizes, oldest first |
| `seek STEP` | Move to an observed step, including zero or halt if retained. Prints replay count |
| `back [N]` | Undo up to 4,096 instructions per command, refilling from checkpoints as needed |
| `reverse-continue [N]` | Search backward through retained visits and watched changes |

A step counts completed bytecode instructions. A trap creates no step. Seeking past a trap or outside the range fails without moving. With recording off, the range ends at the current position after rewind. With recording on, the newest observed position stays available. Normal execution can extend it. Snapshots are in memory for one session. Every 1,024 steps the debugger saves a checkpoint, evicting oldest first to fit 32 snapshots and 16 MiB of logical storage. `history` reports the actual range. Terminal text already printed stays on screen.

## Watch stores in either direction

Start the same example with `--input 500 --checkpoints`. Use `state` to find numbered slots and `list` to see stores.

~~~text
watch main:1
continue
continue
reverse-continue
unwatch main:1
watch @0:0
watches
continue
reverse-continue
heap @0
quit
~~~

The first two stops show n initialized to 500 and then changed to 499. Reverse continue restores 500. The cell watch then sees 500 become 998 and restores 500 on reversal. A local target uses the function name and zero-based slot across recursive calls. A cell target uses the object ID and zero-based offset. Up to 32 watches can be active. Only stores that change a value fire. `continue` stops after a matching store and `reverse-continue` just before it. Explicit step, back and seek ignore stops. See the [watchpoint semantics](docs/design.md#watchpoints) for allocation and frame lifetimes.

## Language

Programs start at a parameterless main function. Functions can call each other and recurse. Use lexical let declarations, assignment, while loops, if/else, and return. A function that reaches its end returns zero. Values are signed 64-bit integers or heap references. Arithmetic is checked. Zero is false and any other integer is true.

| Primitive | Behavior |
| --- | --- |
| read() | Consume one integer from the fixed input tape |
| emit(value) | Append a value to the transcript and return it |
| alloc(size) | Allocate an array of zero-filled cells and return its reference |
| load(array, index) | Read a zero-based array cell |
| store(array, index, value) | Replace a cell and return its new value |

Group expressions with parentheses. The infix operators are arithmetic, equality, and integer ordering. Line comments start with two slashes. Each expression statement, declaration, assignment, or return ends with a semicolon.

## Boundaries

The debugger keeps up to 4,096 immediate undo records. The default instruction budget of run and continue is 100,000 and can be changed with the steps flag. Source files are capped at 64 KiB. The VM allows 64 frames, 4,096 operands, 32,768 heap cells, and 4,096 recorded values in each I/O direction.

Input and output belong to the VM state. The CLI prints from that state. Programs have no primitives for external files, clocks, network connections, or subprocesses.

## Developer quickstart

Use the stable native Rust toolchain with rustfmt and Clippy. No services or databases are needed.

~~~sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --locked --release
cargo build --locked --release
cargo doc --locked --no-deps
target/release/spoolstep --help
~~~

Tests verify whole-state equality at every instruction through reverse execution and replay. They also exercise trap atomicity, bounded history, recursion, and the terminal interface. See the [design](docs/design.md), [measurements](benchmarks/README.md), [local release verification](docs/release-0.2.0.md), [changelog](CHANGELOG.md) and [MIT license](LICENSE).

## Embed the debugger or share a replay

Rust clients can compile once and create a `session::Session` for each input tape. Execute typed actions, inspect frames and state, set watches and breakpoints, and supply cancellation callbacks. The [embedding example](examples/embed.rs) uses the dependency-free session API. Run it with `cargo run --locked --no-default-features --example embed`.

The current source checkout includes the optional portable replay adapter in the default CLI. Preview an export before recording it, then validate or reopen the resulting recipe in another process.

~~~sh
spoolstep record examples/replay.spool --input 500 --checkpoints --sample 3500 --preview
spoolstep record examples/replay.spool --input 500 --checkpoints --sample 3500 --output replay.json
spoolstep validate replay.json
spoolstep reopen replay.json --debug
~~~

Recipes can contain exact source and input, so review the preview before sharing. `--source-reference` stores the source digest and requires explicitly supplying `--source` when reopening. `--redact` produces a view-only record. The [recipe format](docs/replay-recipe.md) documents canonical state hashes, stops, compatibility and resource limits. Dependencies for portable recipes are confined to the optional `portable-replay` Cargo feature. To embed only the core, use `default-features = false`.

## Browser debugger

The current source checkout also includes a static browser debugger. It runs the Rust engine in a WebAssembly worker. From the repository root:

~~~sh
rustup target add wasm32-unknown-unknown --toolchain stable
npm --prefix web ci --ignore-scripts --no-audit --no-fund
npm --prefix web run build
PORT=48327 npm --prefix web run serve
~~~

Open [http://127.0.0.1:48327/](http://127.0.0.1:48327/) and select **Compare identical output** to locate the first differing heap destination between the two intervals programs. The [browser guide](web/README.md) covers local import, replay export, offline use, installation, verification and the comparison contract.

## Embedded use, CI and editor

The [standalone Rust consumer](consumer/README.md) uses the locally packaged candidate from an independent Cargo application. It models a synthetic shipping discount rule and records the first incorrect decision at the 10,000-cent threshold.

Build the provider-neutral suite runner and DAP adapter:

~~~sh
cargo build --release --locked --manifest-path adapters/native/Cargo.toml
SPOOLSTEP_SUITE="$PWD/adapters/native/target/release/spoolstep-suite" bash ci/run-suite.sh consumer/ci-pass.json /tmp/spoolstep-corrected none
SPOOLSTEP_SUITE="$PWD/adapters/native/target/release/spoolstep-suite" bash ci/run-suite.sh consumer/ci-fail.json /tmp/spoolstep-faulty full
node editor/package.mjs
~~~

The faulty suite exits with status 1 and the explicit `full` policy produces a synthetic failure recipe. The browser debugger and local VS Code extension reopen it at the verified operation. Choose [the interactive guide](web/README.md) for the browser, [the editor guide](docs/editor.md) for local VSIX installation, and the [CI example](ci/examples/spoolstep-suite.yml) for an unactivated hosted workflow template. The [adoption exercise](docs/adoption-exercise.md) is prepared for an independent participant.

Run `bash ci/verify-phase3.sh` for local cumulative qualification and consult the [phase handoff](docs/engineering/phase-3.md) for the release decision and rollback instructions.
