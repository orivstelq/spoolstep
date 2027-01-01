#!/bin/sh
# From the repository root on macOS. Pass a separate label for each build.
set -eu
label=${1:?supply a label}
shift
cargo build --locked --release --lib --no-default-features
rustc --edition=2024 -O benchmarks/measure.rs --extern spoolstep=target/release/libspoolstep.rlib "$@" -o "target/measure-$label"
for workload in loop heap call; do
  for sample in 1 2 3 4 5; do
    /usr/bin/time -l "target/measure-$label" "$workload"
  done
done
