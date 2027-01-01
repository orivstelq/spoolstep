# Local measurements for v0.2.0

Apple M2, macOS 27.3 arm64, rustc 1.100.1. The driver links the Cargo release library with rustc -O. No terminal rendering occurs in timed loops. All modes use identical source strings in [measure.rs](measure.rs), input [1], 4,096 undo records, 65,536 forward instructions and 4,096 immediate reversals per fresh machine. The loop increments an integer, the heap case reads and writes a 4,096-cell array and the call case repeatedly sums down from 40 recursively.

Each process times 4,096 compiles including destruction and 32 execution repetitions. Each cell below is the median of five process results except the RSS column, which is the **largest** maximum resident set size reported by macOS /usr/bin/time -l across the five processes. Rates are millions of bytecode instructions per second. Reverse measures the undo path only. The enabled run includes creating the initial checkpoint in forward time. Its whole-process RSS includes a subsequent seek experiment as well.

## Interleaved comparison

The tag is a784f35, the reverse-continue base is 9e011cd and both RC modes use 3ca640e. Each sample cycles through these four binaries in table order before the next repetition. See the [interleaved measurements](raw/interleaved).

| Workload | Build | Compile ns | Forward M/s | Reverse M/s | Peak RSS bytes |
|---|---|---:|---:|---:|---:|
| Loop | Tag | 1607 | 38.295 | 87.093 | 2981888 |
| Loop | Base | 1576 | 37.651 | 88.247 | 2998272 |
| Loop | RC default | 1606 | 40.421 | 91.109 | 2965504 |
| Loop | RC checkpoints | 1589 | 39.407 | 90.374 | 3358720 |
| Heap | Tag | 3081 | 35.459 | 82.628 | 3112960 |
| Heap | Base | 3121 | 34.054 | 83.289 | 3096576 |
| Heap | RC default | 3052 | 38.550 | 83.342 | 3112960 |
| Heap | RC checkpoints | 3061 | 35.594 | 83.421 | 5652480 |
| Calls | Tag | 3100 | 29.850 | 72.611 | 3096576 |
| Calls | Base | 3167 | 29.541 | 74.022 | 3080192 |
| Calls | RC default | 3172 | 30.958 | 74.902 | 3080192 |
| Calls | RC checkpoints | 3132 | 30.256 | 73.400 | 3932160 |

In this series default forward throughput exceeded the tag by 5.6%, 8.7% and 3.7% respectively. Enabling checkpoints reduced forward throughput versus the same RC by 2.5%, 7.7% and 2.3%. The heap workload has the largest snapshot payload and peak memory increase. The call workload's default compile time rose by 72 ns versus the tag.

Treat small differences cautiously. The [initial separate runs](raw) showed a regression in default recursive undo throughput (68.875 versus 77.290 M/s on the tag) that did not recur when interleaved. A slow enabled loop process recorded 9.957 M/s. Both series retain all samples. These short runs on a shared machine do not isolate CPU frequency, scheduling, allocator behavior or code layout. No speculative VM optimization was made on that evidence.

## Candidate-only operations

After 65,536 steps, alternate 512 pairs of seeks to 35,839 (1,023 steps from checkpoint 34,816) and 65,536 (exact checkpoint). Replay rate includes restoration, rebuilding undo and replacing old state. Exact restore includes disposing of the previous ring. Times are medians of per-process means. The byte columns measure populated storage at step 65,536 with 32 snapshots and 4,096 undo records. Neither baseline has absolute seek or a logical byte counter.

| Workload | Seek µs | Replay M/s | Exact restore µs | Checkpoint bytes | Undo bytes |
|---|---:|---:|---:|---:|---:|
| Loop | 21.540 | 47.491 | 5.089 | 7536 | 791104 |
| Heap | 25.004 | 40.912 | 6.889 | 2106656 | 802768 |
| Calls | 28.431 | 35.981 | 7.750 | 60640 | 811440 |

The [capture experiment](raw/capture.txt) separately times the instruction at each 1,024-step boundary, first off and then on. It skips the first 32 boundaries and averages the next 512 per process. Median boundary times went from 37 to 252 ns for the loop, 42 to 1,771 ns for the heap and 45 to 780 ns for calls. These include the instruction itself, timer overhead and FIFO eviction when enabled.

## Reproduction

Run from the repository root on macOS. Use a fresh results directory outside the tracked raw files. The driver and scripts are standalone. The build script selects the dependency-free core with `--lib --no-default-features` when linking the benchmark driver. To rebuild historical drivers, keep a copy of the benchmark scripts and driver available alongside the baseline source at the revisions above, with the same relative paths. Run the tag and base commands at their respective revisions, then the remaining commands at the candidate. The added capture function is compiled only with its explicit cfg.

~~~sh
sh benchmarks/run.sh tag
sh benchmarks/run.sh base
sh benchmarks/run.sh candidate
sh benchmarks/run.sh checkpoints --cfg checkpoints
sh benchmarks/run.sh capture --cfg capture
sh benchmarks/interleave.sh target/new-comparison
uv run --offline benchmarks/summary.py
~~~

The last command summarizes the checked-in raw files with the Python standard library. For new samples redirect both stdout and stderr from each run.sh invocation to a separate label.txt and use the same directory structure as raw. Python is optional for reporting and is absent from the product and Rust tests.
