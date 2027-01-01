#!/usr/bin/env bash
# Portable local CI entry point. Does not swallow the runner's exit status.
set -euo pipefail
suite=${1:?supply suite JSON}
output=${2:?supply a new report directory}
policy=${3:-none}
runner=${SPOOLSTEP_SUITE:-spoolstep-suite}
case "$policy" in none|full|redacted) ;; *) echo 'Expected none, redacted or full export policy' >&2; exit 2;; esac
mkdir -p "$output"
if [[ -e "$output/report.json" || -e "$output/status.txt" ]]; then echo 'Report already exists' >&2; exit 2; fi
args=("$suite" --export "$policy")
if [[ "$policy" != none ]]; then args+=(--artifacts "$output/artifacts"); fi
if "$runner" "${args[@]}" > "$output/report.json" 2> "$output/runner.stderr"; then status=0; else status=$?; fi
printf '%s\n' "$status" > "$output/status.txt"
exit "$status"
