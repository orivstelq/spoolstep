# Spoolstep design

Spoolstep runs small programs in a terminal and lets the operator reverse an instruction through calls, heap effects, and recorded input or output. An operator can load a local source file, list its compiled instructions, stop at source line breakpoints, inspect the current state, and step or rewind the same program.

## Execution model

The language uses signed 64-bit integers and numbered heap references. Source files contain named functions, lexical locals, assignment, conditionals, loops, and return statements. Expressions compile to typed operand-stack instructions with source line metadata. Each call saves its own instruction pointer, local slots, and operand stack boundary. Heap operations allocate bounded arrays of values, read one cell, or replace one cell.

The VM takes a fixed integer input tape. Reads advance a reversible cursor. Output is appended to a transcript in VM state. Only the CLI renders the transcript to the terminal. Terminal display has its own lifetime. The language has no filesystem, network, process, clock, or randomness primitives.

## Undo and limits

In the debugger, every successful bytecode instruction stores an undo record. The record holds its original program counter, any changed local or heap cell, the consumed operand tail, and optional call or return frame data. The old cursor, result and transcript length complete the record. Reverse execution restores the recorded state and discards that undo record. Stepping forward executes the instruction again against the same input tape. Runtime traps leave state intact.

The debugger retains a fixed number of undo records and displays how far it can rewind. Frames, operands, heap cells, source text, input records, output, and instructions per execution command have explicit limits.

## Breakpoint visits

A visit continues while the instruction pointer advances by one in the same frame on the same source line. A change of line, a nonsequential jump, a call, or a return starts another visit. After a breakpoint stop, `continue` bypasses the rest of that visit, even across a forward instruction limit.

`reverse-continue` undoes instructions until it reaches an earlier visit’s first instruction on an active breakpoint line. The previous undo record supplies the instruction pointer and identifies frame changes. When a record is evicted, the VM keeps only its instruction pointer if the frame stayed the same. This lets the debugger distinguish a real entry from a partial visit at the oldest retained state. Without checkpoints the evicted instruction is lost. With recording enabled, a refill can reconstruct it while its starting state remains accessible.

## Checkpoint design for v0.2

The debugger opts in with `--checkpoints`. The library accepts `Machine::enable_checkpoints` once at step zero. Step zero is the initial state and step N is the state after N successful instructions, including the final return. A trap has no successor position. Polling a halted machine does not advance time. The program and owned integer tape remain immutable throughout the session.

* Each checkpoint owns a deep copy of State (steps, frames with function, PC, base and all local slots, operand stack, all objects and cells, heap cell count, input cursor, transcript and result). It also stores the previous same-frame PC or a frame boundary. This preserves visit detection even at the first instruction after restoration. Breakpoints and terminal output belong to the debugger.
* Record zero, then every 1,024 steps on first passage only. Keep a high-water step across rewinds. Re-execution cannot fork the timeline. Evict oldest first to fit both 32 checkpoints and 16 MiB. A snapshot fits within 1 MiB under VM limits, and a compile-time check guarantees at least 17 fit. Thus the oldest checkpoint covers the maximum 16,384-record undo ring even at an interval boundary. The newest point is the high-water step. Without checkpoints, expose only the remaining undo window through the current step.
* Seek checks the range before mutation. A no-op or a backward target in the ring needs no replay. Otherwise restore the last checkpoint at or before the target and execute silently in an isolated machine with recording disabled. Transfer state, predecessor and rebuilt undo ring only on exact success. Failed seeks preserve the machine, retention and debugger resume state. Successful moves reset breakpoint bypass. Explicit seeks ignore stops.
* Back and reverse searches consume available undo first. At an empty ring the debugger can replay from the preceding checkpoint through the current step to recover a batch of undo records. Each restore spans at most 1,024 instructions. Limit aggregate debugger replay per command to 32,768 instructions. The CLI ring holds 4,096 records, so each full refill covers an interval. No replay writes to the terminal or consults external state.
* Account logical bytes using checked sums and products of Rust type sizes and populated array lengths, including nested allocations. Undo records include consumed operands and returned locals. These figures exclude unused capacity, allocator metadata, shared code, session controls and allocator or OS effects. They do not predict RSS. Bound restore scratch separately by one machine with at most 1 MiB of state, a 4,096-integer tape and up to 1,024 undo records (at most 16 consumed arguments and 64 returned locals per compiled instruction). Enforce a 4 MiB logical ceiling including a working delta. A failed replay discards its temporary state.

## Watchpoints

The debugger keeps up to 32 distinct locations. `watch f:2` selects compiler slot 2 in every activation of f. Shadowed names get separate slots. A slot lives for the frame, including across loop iterations. Declaration stores can change an unset slot or overwrite its earlier value. Calls bind parameters and returns remove frames without firing watches. Later assignments to parameters count. `watch @0:1` selects cell 1 of object 0, including writes through aliases. An object ID below 1,024 and offset below 4,096 can be watched before allocation. A cell that never exists cannot match. Allocation and its reversal do not count.

Only successful stores that change the value match. The debugger compares the latest undo record with the current frame or cell. Forward continue stops after the store. Reverse continue examines the record before undo, stops immediately before the store and reports the inverse transition. An immediately repeated forward continue can therefore reproduce the change. A forward breakpoint on the store stops first. A reverse watch at the same position takes priority over the source breakpoint. Stepping, explicit back, seek and internal replay ignore both kinds of stop.

Watches survive frame exits, rewind and checkpoint restoration. They need no event log. Reconstructed undo batches support the same matching until the oldest available step. A trap adds no record and cannot trigger a watch. Watch arguments are parsed locations only.

## Compiler and execution invariants

The tokenizer checks the 65,536-byte source limit before parsing. Identifiers have at most 64 bytes. The parser limits block and expression recursion to 48 levels each and caps each expression at 192 tokens, bounding left-associated trees too. At most 64 functions compile. The parser limits parameters and arguments to 16. The compiler assigns up to 64 distinct slots per function and resolves the innermost declaration first. The signed minimum has a dedicated literal case.

The compiler resolves names and arities before execution. Only compiled programs can enter the public VM API. Functions end with a zero return fallback, so a patched branch to the end of a block always has a successor. Fetch validates the instruction pointer. Slot and function indexing trust the compiler. Expression code leaves one value, statement code consumes its temporary values, and a call saves the stack length below its arguments. The callee cannot consume operands below that base. A return restores the caller's pending operands and supplies a single result, or halts with no live frame.

Integer operations and the absolute counter use checked arithmetic. Objects are append-only and references remain stable until allocation is undone in reverse order. The VM validates object and cell before changing a store. The heap count must equal the sum of object lengths. At most 1,024 arrays of 1 to 4,096 cells fit under the 32,768-cell ceiling. A trap restores the original PC and delta, never entering either history tier. Retrying a trap while resuming a breakpoint stays in the same visit.

## Library and limits

`Machine::reverse` pops exactly one available undo record. It never triggers replay. `refill_history` can reconstruct a batch at the current position when the ring empties. A zero-length ring still supports checkpoint seeks, without individual undo. `history_range` is constant time. `history_info` scans the ring for logical storage totals. A seek to an exact checkpoint can leave the ring empty. Within the immediate ring, seeking backward consumes one delta per instruction. Elsewhere one seek replays at most 1,023 instructions. A forward seek may reconstruct from a checkpoint earlier than the current step.

The configuration is fixed. The CLI limits forward execution to 100,000 instructions per command by default, configurable up to 1,000,000. Reverse command limits and replay allowances are independent. Reverse searches leave the cursor where the search stops. Only seek promises atomic navigation. Logical limits bound populated data. The allocator can reserve spare capacity and process-wide allocation failure is outside the recoverable VM trap model. There is no persistent log, arbitrary state editing or native process debugging.

## Verification strategy

The original tests compare every state while undoing and replaying a complete program. The replay suite saves a forward trace without checkpoints, compares full State values and source visit flags, then mixes exact restores, random access and individual undo. State equality includes private heap counts and frame bases. Fault injection simulates an impossible high-water mark beyond a trap or halt and tests counter exhaustion. A separate trace checks 6,144 reverse transitions across same-line recursion, returns, conditional jumps and loop edges.

Six generated programs use seeds 1 through 6, loop bounds 81 through 86 and odd-term multipliers 3 through 18. An independent Rust sum checks the result and transcript. The longer example and recursive alias test use seeds 42 and 91. Each trace has fewer than 20,000 steps and 128 sampled seeks. The generator updates a u64 by multiplying by 6364136223846793005 and adding one modulo 2^64, then takes the remainder modulo the number of positions. The forward trace shares the production interpreter, so these checks cannot establish all language semantics or prove correctness.

## Sources

- [Engineering Record and Replay for Deployability](https://www.usenix.org/conference/atc17/technical-sessions/presentation/ocallahan) motivates an explicit boundary for nondeterminism.
- [GDB reverse execution](https://sourceware.org/gdb/current/onlinedocs/gdb.html/Reverse-Execution.html) informed terminal debugger command behavior.
- [Crafting Interpreters, Calls and Functions](https://github.com/munificent/craftinginterpreters/blob/master/book/calls-and-functions.md) describes operand-stack frames and saved instruction pointers.

## Embedding and portable recipes

`session::Session` owns a `Machine`, the active breakpoint and watch sets and breakpoint visit bypass. The CLI parses commands and renders typed `Stop` values. `Session::execute` accepts a typed action, independent forward/reverse instruction and replay allowances, and a cancellation callback. A host may run the command in a worker and poll an atomic cancellation flag. Cancellation commits the position reached so far. Checkpoint restore is atomic and bounded to 1,024 replay instructions between cancellation polls.

A `StopId` identifies a committed position by process-local session ID and movement revision. Repeated inspections and failed seeks preserve it. Any successful movement makes prior `FrameHandle`s stale, including a rewind to the same instruction reached earlier. Frame handles select one activation at the current position, with depth zero at the entry frame. Function-slot watches continue to match across activations. `last_store` describes the latest completed instruction when its undo record is retained, including identical before and after values. `last_change` filters identical stores. Both return `None` if that instruction did not store or its record is unavailable. When a checkpoint restore has an empty undo window, the prior store may be unavailable.

A session requires a positive undo capacity up to 16,384 records. `Machine` continues to support zero undo capacity for ordinary execution. `ReplayError` provides a typed navigation failure, while the original `Machine::seek` and `refill_history` still return `Error`. Logical history accounting and source visit rules are unchanged.

Portable replay is an optional adapter that compiles exact UTF-8 source and verifies the immutable tape before executing a new session. Recipe fingerprints describe observable state in a platform-independent byte format. The source and input digests, history settings and terminal stop are checked separately. The replay format and limits are in [replay-recipe.md](replay-recipe.md).

## Resumable commands and browser worker

`Session::begin` creates a cursor bound to a session's committed position. `Session::poll` executes a bounded instruction slice and returns `Progress::Pending` or `Progress::Stopped`. The cursor preserves the reverse-search visit state and total replay and instruction allowances across slices. `Session::execute` remains the synchronous entry point and uses the same implementation. A command observer receives committed forward `InstructionEvent` records with the executed function, frame depth, instruction index, source instruction, source visit entry and optional store. Traps produce no completed event. Callers serialize commands and breakpoint/watch edits while polling.

The browser adapter wraps a compiled program and borrowed session in an isolated self-referential owner. A raw bounded JSON ABI exchanges input and output buffers in WebAssembly linear memory. A dedicated worker yields between slices, uses revision and request identities, and accepts cancellation independently of the instruction stream. Source or tape changes invalidate old replies. The browser retains one previous session for comparison. State projection uses bounded pages for bytecode, frames, locals, heap cells, operands, input, recorded output and write events. Integers use canonical strings and object references retain numeric IDs. Recipe validation runs in a separate staging session and installs it only after verification. Local exports reproduce the selected state according to recipe v1.

The comparison trace observes actual completed stores and uses an occurrence key built from the function name, static store ordinal and dynamic occurrence count. It keeps a bounded event window and the latest observed endpoint summary for each retained run. Navigation uses the actual event step from each individual binary. The caller's source visit locates the start of the argument computation. Unknown, unmatched and ambiguous cases are surfaced in the browser. See [the browser guide](../web/README.md) for the inspection scope and deployment and offline workflow.

## Native adapters and independent consumers

The native adapters crate links the public compiler and session API with the optional portable replay feature. It owns programs and borrowed sessions through the same isolated ownership strategy as the browser. The suite runner bounds file paths, total instructions, cases and exports. Full and view-only failure artifacts require an explicit export policy. The independent sample uses the published package layout from a locally staged candidate and validates the synthetic rule through a host oracle.

The DAP binary serves framed JSON over stdio with an independent bounded reader thread and one execution owner. Long continue and reverse searches poll a shared command in slices. Source stepping composes explicit bytecode actions and source visit identity; activation-scoped inspection handles are invalidated on command start. The extension uses an executable descriptor and forwards the standard protocol. `Session::last_store_position` identifies a retained preceding store and its exact function, instruction and source line, including same-value stores. Both browser and editor can display the store operation that precedes the current completed position.
