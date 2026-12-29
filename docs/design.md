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

`reverse-continue` undoes instructions until it reaches an earlier visit’s first instruction on an active breakpoint line. The previous undo record supplies the instruction pointer and identifies frame changes. When a record is evicted, the VM keeps only its instruction pointer if the frame stayed the same. This lets the debugger distinguish a real entry from a partial visit at the oldest retained state. It cannot undo the evicted instruction.

## Verification

Compare the complete machine state after each instruction with saved checkpoints, then reverse over every operation and observe those states in descending order. Replay the same steps and compare the final transcript, input cursor, heap, locals, stack, and frame positions. Exercise trap atomicity, stack depth, history eviction, constancy of compiled source positions, and the real CLI through piped input.

## Sources

- [Engineering Record and Replay for Deployability](https://www.usenix.org/conference/atc17/technical-sessions/presentation/ocallahan) motivates an explicit boundary for nondeterminism.
- [GDB reverse execution](https://sourceware.org/gdb/current/onlinedocs/gdb.html/Reverse-Execution.html) informed terminal debugger command behavior.
- [Crafting Interpreters, Calls and Functions](https://github.com/munificent/craftinginterpreters/blob/master/book/calls-and-functions.md) describes operand-stack frames and saved instruction pointers.

## Checkpoint design for v0.2

The debugger opts in with `--checkpoints`. Enable recording only on a fresh machine. Step zero is the initial state and step N is the state after N successful instructions, including the final return. A trap has no successor position. Polling a halted machine does not advance time. The program and owned integer tape remain immutable throughout the session.

* Each checkpoint owns a deep copy of State (steps, frames with function, PC, base and all local slots, operand stack, all objects and cells, heap cell count, input cursor, transcript and result). It also stores the previous same-frame PC or a frame boundary. This preserves visit detection even at the first instruction after restoration. Breakpoints and terminal output belong to the debugger.
* Record zero, then every 1,024 steps on first passage only. Keep a high-water step across rewinds. Re-execution cannot fork the timeline. Evict oldest first to fit both 32 checkpoints and 16 MiB. A snapshot fits within 1 MiB under VM limits, so even 16 consecutive intervals' starting points fit. Immediate undo can extend the range further. The newest point is the high-water step. Without checkpoints, expose only the remaining undo window through the current step.
* Seek checks the range before mutation. A no-op or a backward target in the ring needs no replay. Otherwise restore the last checkpoint at or before the target and execute silently in an isolated machine with recording disabled. Transfer state, predecessor and rebuilt undo ring only on exact success. If an unusually long undo ring precedes the oldest checkpoint, forward seeks in that prefix can replay from the live position. Failed seeks preserve the machine, retention and debugger resume state. Successful moves reset breakpoint bypass. Explicit seeks ignore stops.
* Back and reverse searches consume available undo first. At an empty ring the debugger can replay from the preceding checkpoint through the current step to recover a batch of undo records. Each restore spans at most 1,024 instructions. Limit aggregate debugger replay per command to 32,768 instructions. The CLI ring holds 4,096 records, so each full refill covers an interval. No replay writes to the terminal or consults external state.
* Account logical bytes using checked sums and products of Rust type sizes and populated array lengths, including nested allocations. Undo records include consumed operands and returned locals. These figures exclude unused capacity, allocator metadata, shared code, session controls and allocator or OS effects. They do not predict RSS. Bound restore scratch separately by one machine with at most 1 MiB of state, a 4,096-integer tape and up to 1,024 undo records (at most 16 consumed arguments and 64 returned locals per compiled instruction). Reserve a 4 MiB logical ceiling including a working delta. A failed replay discards its temporary state.
