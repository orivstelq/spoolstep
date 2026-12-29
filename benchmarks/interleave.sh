#!/bin/sh
# Run after building all four drivers with run.sh. Supply a new output directory.
set -eu
dir=${1:?supply a new output directory}
mkdir "$dir"
for workload in loop heap call; do
  for sample in 1 2 3 4 5; do
    for label in tag base candidate checkpoints; do
      /usr/bin/time -l "target/measure-$label" "$workload" >>"$dir/$label.txt" 2>&1
    done
  done
done
