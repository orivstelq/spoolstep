# Spoolstep browser debugger

The browser debugger runs the existing Rust compiler, reversible VM and typed `Session` through a dedicated WebAssembly worker. The static build consists of HTML, CSS, JavaScript, the Wasm module, examples and license notices. A static HTTP server is sufficient. Program source, input and execution state stay in browser memory. Exported recipe files are downloaded explicitly to the local device.

## Build and launch

From the repository root with the existing stable Rust and Node toolchains:

```sh
rustup target add wasm32-unknown-unknown --toolchain stable
npm --prefix web ci --ignore-scripts --no-audit --no-fund
npm --prefix web run build
PORT=48327 npm --prefix web run serve
```

Open [http://127.0.0.1:48327/](http://127.0.0.1:48327/). The build itself uses Node standard-library modules and the locked Rust adapter. Playwright is used only for tests. The native root Cargo lockfile remains independent. To reproduce a static hosting subpath, use `BASE_PATH=/spoolstep/ PORT=48327 npm --prefix web run serve` and open `/spoolstep/`. Deployable content is under `web/dist/`.

For an offline copy, retain the `dist` directory and `serve.mjs` together, then run the static server without internet access. Alternatively, choose **Offline → Enable offline app** on localhost or HTTPS to cache the application shell explicitly. The service worker only caches the application assets and built-in example recipes. Use the browser's app or bookmark controls to return to the cached page. A browser refresh starts a fresh debugger. Source and tape can be restored from a local file or a verified replay recipe.

## Investigation

1. Select **Compare identical output**. The debugger executes both intervals variants with input `3,0,5,1,7,0,4`. The comparison displays actual output and heap snapshots.
2. Jump to the first differing destination. Both store occurrences execute the same named function and static store site, but the flipped program writes `@0[1]` at step 29 whereas the original writes `@0[0]` at step 27. Both store 5 over 0.
3. Inspect the heap and use **Last write** to see the retained occurrence. **Index computation** rewinds to the caller's line visit at step 13. Use Step, Back, Continue, Reverse continue and Seek to explore.
4. Choose **Preview export** and download the recipe. Redacted exports are explicitly view-only. The source and input are included in ordinary exports. Open the recipe from the local file picker, drop zone, or CLI with `spoolstep validate recipe.json`.

The comparison aligns dynamic `function name / static heap-store ordinal / occurrence` identities. A different source line or changed store-site count marks matched identities ambiguous. Unpaired identities are unmatched. The latest observed endpoint provides the comparison transcript and heap preview even while the debugger inspects earlier positions. The displayed heap preview covers the first 32 cells of object zero; large heaps use the paged inspector. Matching event sequences are evidence about those occurrences only. When an event's pre-store position falls outside accessible history, the jump is unavailable. Last-write queries report the latest observed write for the selected object and cell inside current retained history, or unknown if earlier evidence may be evicted or truncated.

The editor creates a new source revision on every source, tape or checkpoint edit. Compile starts a new session and retains one previous session for comparison. Reset creates a fresh current session. Cancel preserves the committed prefix. Terminating the worker loses live state; reopen a saved recipe to verify and reconstruct the position. Import of an incomplete reference can use the exact local editor source or tape through **Verify with editor payload**.

Portable v1 export captures the current state at its completed step. A halt or trap retains its natural stop kind. Other live positions use an instruction budget stop (the initial position uses the entry breakpoint). Arbitrary interactive breakpoint/watch histories remain outside recipe v1. Import verifies the source and tape digests, actual terminal stop, and every requested state fingerprint in bounded slices. Failed or cancelled imports preserve the previous committed session.

## Tests and measurements

```sh
npm --prefix web run check
cargo test --locked --manifest-path web/engine/Cargo.toml
npm --prefix web test
node web/tests/measure.mjs
node web/tests/walkthrough.mjs
```

Build the current native release with `cargo build --release --locked` first for the parity tests. Playwright requires its matching local browser binaries. The browser tests exercise a production build under a static subpath, local import and export, worker revisions, responsive layout and offline shell. The measurement and walkthrough scripts launch their own loopback-only static servers. They save outputs under the ignored `.phase2/` directory by default. Set `PHASE2_EVIDENCE_DIR` to use a different local evidence directory.
