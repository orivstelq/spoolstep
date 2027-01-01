# Editor integration

Spoolstep ships a separate native stdio Debug Adapter Protocol adapter and a thin VS Code extension. The adapter implements the Microsoft [DAP specification](https://microsoft.github.io/debug-adapter-protocol/specification) and its [launch and breakpoint sequencing](https://microsoft.github.io/debug-adapter-protocol/overview). The extension uses the standard executable descriptor from the [VS Code debugger extension API](https://code.visualstudio.com/api/extension-guides/debugger-extension). The adapter executes only the existing public Rust debugger session.

## Build, install and open

```sh
cargo build --release --locked --manifest-path adapters/native/Cargo.toml
node editor/package.mjs
code --install-extension editor/dist/spoolstep-debugger-0.3.0-darwin-arm64.vsix
```

Build the appropriate native binary for the host. For release distributions, run `python3 ci/repro-adapters.py /path/to/new-build-directory` and package its verified `spoolstep-dap` executable with `node editor/package.mjs /path/to/new-vsix-directory /path/to/new-build-directory/spoolstep-dap`. The two independent workspace builds must agree byte for byte before this command succeeds. The package script creates a VSIX with the platform-specific adapter executable and its license notices. For an isolated installation use `--user-data-dir` and `--extensions-dir` pointing to new local directories. Neither the extension nor adapter needs a remote debugger, project command or shell execution. No marketplace distribution is involved.

Open a `.spool` file, choose **Run and Debug**, select **Spoolstep: Current file** and specify recorded integer input as strings. A launch may provide `program` or `recipe` exactly once. `sourceFile` supplies missing source explicitly and `input` supplies a missing tape. `steps` is a positive bounded host instruction allowance (maximum 1,000,000), `history` is 1–16,384, `checkpoints` defaults true, `stopOnEntry` defaults true. Recipe launch verifies compatibility, input and source, all expected samples and terminal stop before installing the new session. It pauses at that verified position.

```json
{"name":"Shipping CI failure","type":"spoolstep","request":"launch","recipe":"${workspaceFolder}/failure.json"}
```

Local recipe source uses a DAP source reference when the exact source is embedded. Source line breakpoints are enabled only for that source. Launch never runs commands from a recipe.

## Semantics and scope

- The adapter implements initialization, launch, configuration completion, source breakpoint replacement, one VM thread, recursive stack traces, scopes, paginated variables, standard next/step in/step out, continue/pause, step back/reverse continue and disconnect. It reports supported configuration, reverse stepping, stepping granularity, data breakpoints and trap information explicitly. Conditional breakpoints, logpoints, write/evaluate mutation, attach, arbitrary processes and raw memory are outside its scope.
- Explicit source steps use source visits. Step In stops at the next visit (including call/return), Next advances to the next visit in the initial activation or its caller, Step Out returns to the calling activation, and Step Back reaches the earlier visit. Same-line jumps, calls and returns split visits. DAP `instruction` granularity performs a single bytecode operation for Next, Step In and Step Back. Source and bytecode explicit navigation follows the CLI's ignore-breakpoints-and-watches step semantics. Continue and Reverse Continue honor active breakpoint visits and value-changing data watches. Both execution styles obey the bounded command budget. Pause cancels the current command between bounded slices and leaves the completed prefix inspectable. Disconnect ends the local adapter process.
- Frame and variable references are monotonically allocated within a session and invalidated before execution resumes. Array and list requests return at most 128 items and advertise item counts. Array references keep the same object identity and cycle-safe lazy expansion. The active stack reflects real frames, including zero frames after halt. A halted session remains paused and reversible until disconnect.
- The Debug Console supports local names, `@object`, `@object[index]`, `$output[index]`, `$result`, `$step`, and `$inputCursor`. No expressions execute code or mutate state. Duplicate local names are ambiguous in read-only expression evaluation, and numbered slots remain available through the Locals scope.
- Data breakpoint info comes from a local slot or object cell. The data ID identifies a compiled function slot across activations or a numbered object cell. Data breakpoints accept write access and stop for value-changing stores, including aliased stores. Same-value stores do not trigger watches. An explicit stepping operation may ignore them. Trap stops expose `exceptionInfo`.
- **Spoolstep: Inspect VM Position** requests `spoolstep/state`, including absolute step, actual function/PC/current line, retained range, checkpoint positions, fingerprint, input cursor, result and the preceding retained store's coordinates. **Spoolstep: Open Verified Replay** opens an explicitly selected local recipe. The custom `spoolstep/seek` request accepts a canonical decimal step string. Output emitted in the editor's console has a separate lifetime from the reversible VM transcript, which is inspectable as a scope.

## Supported-platform qualification

| Platform | Native executable and VSIX |
| --- | --- |
| macOS Apple silicon | Native package and local VS Code extension host qualified |
| Linux x86-64 | Native x86-64 Ubuntu 24.04 and real VS Code host qualified on the release candidate |
| Windows and Intel macOS | Outside this candidate's qualified platforms |

The protocol test client is `editor/tests/protocol.test.mjs` and the real isolated extension-host probe is `editor/tests/host/run.cjs`. The host probe launches the actual installed VSIX and verifies the CI recipe, source frame, read-only decision and reversible motion. See the phase handoff for the measured editor version and results.

## Uninstall or roll back

With the same isolated profile and extension directory used for installation, run `code --uninstall-extension spoolstep-local.spoolstep-debugger` and install the earlier tested VSIX if available. The v0.2.0 native CLI remains a separate published release. Removing this local extension leaves the program and replay files untouched.
