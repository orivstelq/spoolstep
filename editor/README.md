# Spoolstep VS Code debugger (local release candidate)

Install the local VSIX built for your native platform. Open a `.spool` file, choose **Run and Debug**, select **Spoolstep: Current file**, and provide input integers as decimal strings. For a complete portable recipe use **Spoolstep: Open Verified Replay** from the command palette.

The debugger exposes the standard debug toolbar, source breakpoints, a single VM thread, recursive call frames, local variables, operands, heap objects, transcript and input scopes. Select the current frame to inspect its own locals. Use actual VM positions from **Spoolstep: Inspect VM Position**. Numeric values preserve signed 64-bit precision.

Continue and Reverse Continue stop on source visits and value-changing data breakpoints. Explicit Next, Step In, Step Out, and Step Back are source-visit navigation and ignore breakpoints and watches, like the CLI's explicit instructions. Same-line calls, returns and jumps mark distinct visits. The protocol's `instruction` granularity performs a single bytecode instruction for Next, Step In and Step Back; Step Out returns from the selected current activation. Traps pause at their failing instruction. Halted executions remain inspectable and reversible until you disconnect.

Read-only Debug Console expressions are local names, `@0`, `@0[1]`, `$result`, `$step`, `$inputCursor` and `$output[0]`. Object and local data-breakpoint IDs are scoped to the launched compiled program. Watches fire on value-changing stores, including stores made through aliases. Heap arrays and output lists are bounded pages. Old frame and variable IDs become invalid when execution starts moving.

A local recipe is verified before use. Missing source can be supplied through `sourceFile` and missing tape through explicit input strings. A redacted recipe is view-only and cannot launch. No external paths or commands are obtained from a recipe. The adapter does not attach to arbitrary processes, run project commands or execute Debug Console expressions as code.

See the repository's `docs/editor.md` for detailed installation, replay launch and qualification evidence.
