# Changelog

## 0.3.0

- Added reusable typed debugger sessions, portable v1 recipes and cooperative instruction slices with retained store coordinates.
- Added a static WebAssembly browser debugger and deterministic write comparison.
- Added a separately packaged synthetic Rust consumer, bounded CI suite runner and native DAP adapter with a local VS Code extension.
- Prepared local release qualification, reversible candidate patches and deployment-ready static assets.

## 0.2.0

- Added optional in-memory checkpoints, bounded replay and atomic absolute seeking. The debugger reports the retained range and logical history storage.
- Extended reverse-continue and backward stepping to refill exhausted undo history. Retrying a trap preserves the current breakpoint visit.
- Added reversible watchpoints for changed function slots and heap cells, including repeated execution through recursive calls.
- Added a replay example, deterministic state and resource tests, local benchmark inputs and raw measurements. The language, default undo capacity and dependency-free runtime remain unchanged.

## 0.1.0

- Introduced the source compiler, stack VM, checked integer operations, bounded heap, fixed input tape, recorded output, undo and terminal source breakpoints.
