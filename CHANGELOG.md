# Changelog

## 0.2.0 — local release candidate

- Added optional in-memory checkpoints, bounded replay and atomic absolute seeking. The debugger reports the retained range and logical history storage.
- Included reverse-continue from the existing development branch and extended reverse navigation to refill exhausted undo history. Retrying a trap preserves the current breakpoint visit.
- Added reversible watchpoints for changed function slots and heap cells, including repeated execution through recursive calls.
- Added a replay example, deterministic state and resource tests, local benchmark inputs and raw measurements. The language, default undo capacity and dependency-free runtime remain unchanged.

## 0.1.0

- Introduced the source compiler, stack VM, checked integer operations, bounded heap, fixed input tape, recorded output, undo and terminal source breakpoints.
