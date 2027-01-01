# Portable replay recipe v1

A recipe describes a bounded deterministic execution from step zero. A verified match confirms that the supplied source, tape, terminal stop and selected state fingerprints agree with local replay under the specified version. Verification covers reproducibility independently of author identity. Replay uses local verified source and tape and recompiles the source.

## CLI

~~~sh
spoolstep record examples/replay.spool --input 500 --checkpoints --sample 3500 --preview
spoolstep record examples/replay.spool --input 500 --checkpoints --sample 3500 --output replay.json
spoolstep validate replay.json --max-steps 100000
spoolstep reopen replay.json --debug
~~~

Preview runs the bounded program and reports what would be included, byte and input counts, terminal kind and step without writing a file. Recording requires an explicit output path and refuses to overwrite existing files. The default record settings match the debugger (100,000 instructions, 4,096 undo records, optional checkpoints, 32,768 replay instructions allowed per navigation command). Repeat `--break LINE` and `--sample STEP` to specify source breakpoints and selected samples. Record runs until the first breakpoint, halt, trap, or forward budget. Sample requests after that stop are rejected. Version 1 captures forward execution to the first recorded terminal stop.

By default the recipe includes exact source and the complete tape, even unread entries. `--source-reference` omits the source bytes, retaining their SHA-256. `validate` and `reopen` accept explicit `--source FILE` and `--input N,N,...` to provide missing payloads. Both embedded and explicitly supplied payloads must match the recorded digest. No paths or source URLs are stored. Redacted `--redact` exports omit source, tape and their digests and are explicitly view-only. They still contain stop metadata and state hashes, which may reveal information about predictable source or input. Inspect the export before sharing.

`validate` and `reopen` emit a JSON report. A verified match returns exit status zero. Incompatible semantics, missing payloads, exceeded host budgets, divergence, view-only and invalid recipes return nonzero. A verified trap or recorded budget stop itself is a successful verification. `reopen --debug` emits the report and then starts the ordinary terminal debugger at the reconstructed position with the recorded breakpoint set and history settings. Without `--debug`, `reopen` emits just the report and exits.

## JSON schema

The complete v1 interoperability fixtures are [replay-v1.json](../tests/fixtures/recipes/replay-v1.json) and [trap-v1.json](../tests/fixtures/recipes/trap-v1.json). Unknown or duplicate struct fields are rejected. JSON object field order is irrelevant to an import. Writers use the field order listed below. Arrays use their semantic order. All integer values and counters crossing a JSON boundary use canonical base-ten strings, with no plus sign, initial zeros or negative zero. Booleans are JSON booleans. SHA-256 values are lowercase hexadecimal with 64 digits.

| Field | Type and meaning |
| --- | --- |
| `schema` | `"spoolstep-recipe-1"` |
| `semantics` | `"spoolstep-vm-1"` |
| `compiler` | `"spoolstep-compiler-1"` (compiler/source-map contract, independent of package version) |
| `view_only` | Boolean. True prevents replay verification |
| `source` | String containing exact UTF-8 source, or null |
| `source_sha256` | Hash of exact source bytes, or empty for redacted export |
| `input` | Array of decimal signed i64 strings in tape order, or null |
| `input_sha256` | Hash of canonical tape bytes, or empty for redacted export |
| `settings` | Object containing `steps` (positive decimal), `history` (positive decimal), `checkpoints` (boolean), `replay` (decimal `32768`) |
| `breakpoints` | Unique executable positive line strings in numerical ascending order |
| `stop_step` | Completed instruction count as decimal u64 string |
| `terminal` | Tagged terminal object described below |
| `samples` | Array of `{ "step": "...", "sha256": "..." }` objects in strictly increasing numerical step order, including zero and stop |

The terminal object always has `kind`. `halt`, `instruction_budget` have no other fields. `breakpoint` has decimal `line`. `trap` has decimal `line` and `message`. A trap occurs at the **next** instruction and preserves `stop_step`. History retention and terminal kind are independent of state fingerprints.

Reports contain `status`, `detail`, `stop_step`, `terminal`, `samples`, `result`, `transcript` and `consumed_input`. Status values are `verified_match`, `incompatible_semantics`, `absent_source`, `absent_input`, `budget_exhausted`, `divergence`, `view_only` and `invalid_recipe`. For replay observations, values in `result` and `transcript` use canonical signed decimal strings for integers and `@` followed by canonical unsigned decimal for object references. `result` is null if the program has not halted. Unavailable observation fields use null or empty arrays.

## Canonical bytes

The digest algorithm is SHA-256. All byte counts, indices, instruction counters and sizes below are unsigned 64-bit little-endian, irrespective of the host architecture. Signed values are signed 64-bit two's-complement little-endian. Concatenation has no padding or alignment. List encodings are their count followed by each element. A VM value is the single byte `0` followed by a signed integer, or the byte `1` followed by an unsigned object ID. An optional value is byte `0` when absent or byte `1` followed by a VM value when present. String literals used as byte prefixes are ASCII, with `\0` indicating one zero byte.

Source digest uses the exact UTF-8 bytes with no prefix. Tape digest uses `spoolstep-input-1\0`, the number of integers, and the signed integers in order.

State bytes use `spoolstep-state-1\0`, then the following concatenation.

1. Completed step count.
2. Frame count, then frames from entry to current. Each frame has the compiled function index, next instruction index, frame operand base, slot count and optional values in compiler slot order.
3. Operand count and values from oldest to newest.
4. Heap object count, then each object's cell count and values in increasing object and cell index. References encode IDs directly, preserving aliasing and cycles. The total heap cell count is derivable from these lengths.
5. Consumed input count.
6. Transcript count and values in emission order.
7. Optional result.

The encoding depends exclusively on the explicit tags, fixed-width counts and ordered contents defined above. Terminal stop metadata and history configuration are separate. A new incompatible canonical layout, compiler mapping or semantics requires a new corresponding version identifier and fixtures.

## Bounds

Recipe reads stop at 1 MiB plus one byte to detect excess. JSON parsing retains its recursion bound. Source is limited to 64 KiB, tape to 4,096 entries, samples to 64 including zero and terminal, and breakpoints to 1,024. The recipe's forward budget cannot exceed one million completed instructions per replay, and `--max-steps` may lower the host allowance. A declared budget exceeding the allowance fails before replay, even if the recorded stop was earlier. VM frame, operand, heap, transcript and logical checkpoint limits also apply. The state hash is computed only at selected samples. The format checks reproducibility. Author authentication is outside its scope, and historical retention can vary across platforms because logical byte accounting uses native type sizes. Portable validation reconstructs a fresh session and its history by forward execution.
