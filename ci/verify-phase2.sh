#!/usr/bin/env bash
# Local phase-two qualification. All authored output, install roots, and logs remain local.
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root" || exit 1
evidence=${PHASE2_EVIDENCE_DIR:-"$root/.phase2/verify-$(date -u +%Y%m%dT%H%M%SZ)-$$"}
mkdir -p "$evidence" || exit 1
evidence=$(cd "$evidence" && pwd)
status="$evidence/status.tsv"
if [[ -e "$status" ]]; then echo "Evidence directory already contains results" >&2; exit 1; fi
failed=0
run(){
  local label=$1;shift
  printf '%q ' "$@" > "$evidence/$label.command";printf '\n' >> "$evidence/$label.command"
  if "$@" > "$evidence/$label.log" 2>&1;then printf '%s\tPASS\n' "$label" | tee -a "$status";else local result=$?;printf '%s\tFAIL (%s)\n' "$label" "$result" | tee -a "$status";failed=1;fi
}
run disk df -h .
run native env PHASE1_EVIDENCE_DIR="$evidence/native" bash ci/verify-phase1.sh
run web-fmt cargo fmt --manifest-path web/engine/Cargo.toml -- --check
run web-clippy cargo clippy --locked --all-targets --manifest-path web/engine/Cargo.toml -- -D warnings
run web-native-tests cargo test --locked --manifest-path web/engine/Cargo.toml
run deps npm --prefix web ci --offline --ignore-scripts --no-audit --no-fund
run web-check npm --prefix web run check
run web-build npm --prefix web run build
run web-tests env PHASE2_EVIDENCE_DIR="$evidence/browser" SPOOLSTEP_NATIVE="$evidence/native/install/bin/spoolstep" npm --prefix web test
run web-measure env PHASE2_EVIDENCE_DIR="$evidence/performance" node web/tests/measure.mjs
if rustup toolchain list | grep -q '^1\.85\.0-'; then
  run web-msrv cargo +1.85.0 test --locked --manifest-path web/engine/Cargo.toml --target-dir "$root/target/phase2-web-msrv"
else
  printf 'web-rust-1.85.0\tNOT RUN (toolchain unavailable)\n' | tee -a "$status"
  if rustup toolchain list | grep -q '^1\.89\.0-';then run web-rust-1.89 cargo +1.89.0 test --locked --manifest-path web/engine/Cargo.toml --target-dir "$root/target/phase2-web-msrv";fi
fi
run diff git diff --check
printf 'Evidence: %s\n' "$evidence"
exit "$failed"
