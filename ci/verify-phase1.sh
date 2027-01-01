#!/usr/bin/env bash
# Run local qualification sequentially, preserving each command's output and status.
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root" || exit 1
evidence=${PHASE1_EVIDENCE_DIR:-"$root/.phase1/verify-$(date -u +%Y%m%dT%H%M%SZ)-$$"}
mkdir -p "$evidence" || exit 1
evidence=$(cd "$evidence" && pwd)
status="$evidence/status.tsv"
if [[ -e "$status" ]]; then echo "Evidence directory already contains results" >&2; exit 1; fi
failed=0
run() {
    local label=$1
    shift
    printf '%q ' "$@" > "$evidence/$label.command"
    printf '\n' >> "$evidence/$label.command"
    if "$@" > "$evidence/$label.log" 2>&1; then
        printf '%s\tPASS\n' "$label" | tee -a "$status"
    else
        local result=$?
        printf '%s\tFAIL (%s)\n' "$label" "$result" | tee -a "$status"
        failed=1
    fi
}
run rustc rustc --version --verbose
run cargo cargo --version
run source git rev-parse HEAD
run disk df -h .
run fmt cargo fmt --all -- --check
run clippy cargo clippy --all-targets --locked -- -D warnings
run debug-tests cargo test --locked
run release-tests cargo test --release --locked
run docs cargo doc --locked --no-deps
run release-build cargo build --release --locked
run core-tests cargo test --no-default-features --locked
run core-clippy cargo clippy --no-default-features --all-targets --locked -- -D warnings
run core-tree cargo tree --no-default-features --locked
run embed cargo run --quiet --no-default-features --locked --example embed
run diff git diff --check
run install cargo install --offline --locked --path . --root "$evidence/install" --target-dir "$root/target"
cli="$evidence/install/bin/spoolstep"
run cli-version "$cli" --version
run cli-help "$cli" --help
run cli-triangular "$cli" run examples/triangular.spool --input 6
run cli-intervals "$cli" run examples/intervals.spool --input 3,0,5,1,7,0,4
run cli-replay "$cli" run examples/replay.spool --input 500
run cli-compile "$cli" compile examples/intervals.spool
run cli-recipe "$cli" validate tests/fixtures/recipes/replay-v1.json
run cli-trap "$cli" validate tests/fixtures/recipes/trap-v1.json
run cli-reopen "$cli" reopen tests/fixtures/recipes/replay-v1.json
mkdir -p "$evidence/package-work"
run package env RUNNER_TEMP="$evidence/package-work" bash ci/package.sh "$cli" "$evidence/package"
if rustup toolchain list | grep -q '^1\.85\.0-'; then
    run msrv-tests cargo +1.85.0 test --locked --target-dir "$root/target/phase1-msrv"
    run msrv-clippy cargo +1.85.0 clippy --locked --all-targets --target-dir "$root/target/phase1-msrv" -- -D warnings
else
    printf 'rust-1.85.0\tNOT RUN (toolchain unavailable)\n' | tee -a "$status"
    if rustup toolchain list | grep -q '^1\.89\.0-'; then
        run rust-1.89-tests cargo +1.89.0 test --release --locked --target-dir "$root/target/phase1-msrv"
    fi
fi
printf 'Evidence: %s\n' "$evidence"
exit "$failed"
