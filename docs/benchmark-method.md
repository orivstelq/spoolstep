# Native and browser qualification method

This method is declared before collecting the Phase 3 paired data. Historical measurements in `benchmarks/raw/interleaved/` are context. Recompute their per-workload medians with the existing summary script, and calculate the checkpoint overhead as `100 × (checkpoint forward median / unrecorded forward median − 1)`.

For the native candidate, use the archived audited v0.2.0 tree and the current source with the same installed native `rustc`, edition, optimization and unchanged current `benchmarks/measure.rs` driver. Link directly against each dependency-free core. Measure loop, heap and recursive-call workloads in immediate-history and checkpoint-enabled modes. Run five adjacent baseline/candidate process pairs per workload and mode, alternating the first process in each pair. Do not run browser, compiler or archive workloads concurrently with these samples. Capture all output from `/usr/bin/time`. Report the median rate and timing for each side, the median of paired percentage changes and peak RSS when available. RSS is a process observation, separate from logical VM storage.

Predeclared regression triage: flag a throughput reduction of at least 10% in the median paired forward or reverse result when at least four of five pairs regress. Flag a checkpoint seek latency increase of at least 20% with at least four slower pairs. Flag median paired RSS increases at least 25% with at least four larger pairs for investigation. These are local triage triggers, not universal performance limits. Retain raw samples including outliers, and rerun a flagged condition on a quiet machine before asserting a general regression.

Browser results are collected separately with the existing production worker measurement script on Chromium. It records module loading, source compilation, 65,536-instruction commands (including cooperative scheduling), seek distances 1/512/1,023, cancellation, click-to-render latency, snapshot rendering and Wasm memory capacity across repeated two-session cycles. Report browser version and browser load separately from native microbenchmarks. DAP round-trip measurements use a local stdio adapter, repeated `spoolstep/state` requests and elapsed launch-to-first-stop time. Package sizes are measured on native binary and archive, adapter executable, VSIX and static distribution. Clean build comparisons record the exact snapshot, toolchain, manifest and content hashes. Do not infer other architectures or hosted environments from a native local run.

```sh
python3 benchmarks/summary.py
python3 benchmarks/phase3-pair.py --baseline .phase1/start --output .phase3/native-paired
PHASE2_EVIDENCE_DIR=.phase3/browser-performance node web/tests/measure.mjs
PHASE3_EVIDENCE_DIR=.phase3/editor node --test editor/tests/protocol.test.mjs
```
