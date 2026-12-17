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
