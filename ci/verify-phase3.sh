#!/usr/bin/env bash
# Local cumulative qualification. No hosted execution, publication or global installation.
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root" || exit 1
evidence=${PHASE3_EVIDENCE_DIR:-"$root/.phase3/verify-$(date -u +%Y%m%dT%H%M%SZ)-$$"}
mkdir -p "$evidence" || exit 1
evidence=$(cd "$evidence" && pwd)
status="$evidence/status.tsv"
if [[ -e "$status" ]]; then echo 'Evidence directory already contains results' >&2; exit 1; fi
failed=0
run(){
  local label=$1;shift
  printf '%q ' "$@" > "$evidence/$label.command";printf '\n' >> "$evidence/$label.command"
  if "$@" > "$evidence/$label.log" 2>&1;then printf '%s\tPASS\n' "$label" | tee -a "$status";else local result=$?;printf '%s\tFAIL (%s)\n' "$label" "$result" | tee -a "$status";failed=1;fi
}
run disk df -h .
run phase2 env PHASE2_EVIDENCE_DIR="$evidence/phase2" bash ci/verify-phase2.sh
run adapter-fmt cargo fmt --manifest-path adapters/native/Cargo.toml -- --check
run adapter-clippy cargo clippy --locked --all-targets --manifest-path adapters/native/Cargo.toml -- -D warnings
run adapter-tests cargo test --locked --manifest-path adapters/native/Cargo.toml
run adapter-build cargo build --release --locked --manifest-path adapters/native/Cargo.toml
if rustup toolchain list | grep -q '^1\.85\.0-'; then
  run adapter-msrv cargo +1.85.0 test --locked --manifest-path adapters/native/Cargo.toml --target-dir "$root/target/phase2-web-msrv"
else
  printf 'adapter-rust-1.85.0\tNOT RUN (toolchain unavailable)\n' | tee -a "$status"
  if rustup toolchain list | grep -q '^1\.89\.0-';then run adapter-rust-1.89 cargo +1.89.0 test --locked --manifest-path adapters/native/Cargo.toml --target-dir "$root/target/phase2-web-msrv";fi
fi
native="$evidence/phase2/native/install/bin/spoolstep"
suite="$root/adapters/native/target/release/spoolstep-suite"
dap="$root/adapters/native/target/release/spoolstep-dap"
rehearsal=${PHASE3_REHEARSAL_DIR:-"$evidence/rehearsal"}
if [[ -n ${PHASE3_REHEARSAL_DIR:-} ]]; then
  run saved-rehearsal test -s "$rehearsal/rollback.txt"
else
  run rehearsal bash ci/rehearse-phase3.sh "$rehearsal"
fi
if [[ -f "$rehearsal/round-a/work-directory.txt" ]]; then
  independent=$(cat "$rehearsal/round-a/work-directory.txt")/consumer-stage/consumer
  if [[ -x "$rehearsal/round-a/spoolstep-dap" && -x "$rehearsal/round-a/spoolstep-suite" ]]; then
    dap="$rehearsal/round-a/spoolstep-dap"
    suite="$rehearsal/round-a/spoolstep-suite"
  fi
  run ci-pass bash -c 'cd "$1" && SPOOLSTEP_SUITE="$2" bash "$3" ci-pass.json "$4" none' _ "$independent" "$suite" "$root/ci/run-suite.sh" "$evidence/ci-pass"
  run ci-fail bash -c 'cd "$1"; SPOOLSTEP_SUITE="$2" bash "$3" ci-fail.json "$4" full; result=$?; test "$result" = 1' _ "$independent" "$suite" "$root/ci/run-suite.sh" "$evidence/ci-fail"
  run ci-redacted bash -c 'cd "$1"; SPOOLSTEP_SUITE="$2" bash "$3" ci-fail.json "$4" redacted; result=$?; test "$result" = 1' _ "$independent" "$suite" "$root/ci/run-suite.sh" "$evidence/ci-redacted"
  recipe="$evidence/ci-fail/artifacts/case-001.json"
  run same-failure cmp "$rehearsal/round-a/consumer.json" "$recipe"
  run replay "$native" validate "$recipe"
  run suite-corpus "$suite" tests/fixtures/corpus.json
  run protocol env SPOOLSTEP_DAP="$dap" SPOOLSTEP_FAILURE_RECIPE="$recipe" PHASE3_EVIDENCE_DIR="$evidence/editor" node --test --test-concurrency=1 editor/tests/protocol.test.mjs
  run browser-handoff env SPOOLSTEP_NATIVE="$native" SPOOLSTEP_SUITE="$suite" SPOOLSTEP_FAILURE_RECIPE="$recipe" PHASE3_EVIDENCE_DIR="$evidence/browser-handoff" node --test web/tests/phase3-handoff.mjs
  run editor-package node editor/package.mjs "$evidence/editor-package" "$dap"
  if [[ -n "${SPOOLSTEP_CODE:-}" ]]; then
    mkdir "$evidence/vsix"
    cp "$evidence/editor-package/"*.vsix "$evidence/vsix/"
    run editor-host bash ci/verify-editor-install.sh "$evidence"
  elif command -v code >/dev/null 2>&1; then
    mkdir -p "$evidence/vscode/user/User" "$evidence/vscode/extensions" "$evidence/vscode/workspace"
    cat > "$evidence/vscode/user/User/settings.json" <<'SETTINGS'
{"telemetry.telemetryLevel":"off","update.mode":"none","extensions.autoUpdate":false,"extensions.autoCheckUpdates":false,"workbench.enableExperiments":false,"window.restoreWindows":"none","workbench.startupEditor":"none","security.workspace.trust.enabled":false}
SETTINGS
    vsix=$(find "$evidence/editor-package" -maxdepth 1 -name '*.vsix' -print | head -1)
    run editor-install code --user-data-dir "$evidence/vscode/user" --extensions-dir "$evidence/vscode/extensions" --install-extension "$vsix" --force
    run editor-reinstall code --user-data-dir "$evidence/vscode/user" --extensions-dir "$evidence/vscode/extensions" --install-extension "$vsix" --force
    run editor-host env SPOOLSTEP_FAILURE_RECIPE="$recipe" SPOOLSTEP_HOST_REPORT="$evidence/vscode/host-report.json" code --new-window --wait --user-data-dir "$evidence/vscode/user" --extensions-dir "$evidence/vscode/extensions" --extensionDevelopmentPath "$root/editor/tests/host" --extensionTestsPath "$root/editor/tests/host/run.cjs" --skip-welcome --skip-release-notes --disable-workspace-trust "$evidence/vscode/workspace"
    run editor-host-report test -s "$evidence/vscode/host-report.json"
  else printf 'editor-host\tNOT RUN (VS Code unavailable)\n' | tee -a "$status";fi
else
  printf 'consumer-handoff\tBLOCKED (clean rehearsal unavailable)\n' | tee -a "$status";failed=1
fi
run historical-metrics python3 benchmarks/summary.py
if [[ -n ${PHASE3_PAIRED_DIR:-} ]]; then
  run paired-existing test -s "$PHASE3_PAIRED_DIR/summary.json"
else
  mkdir "$evidence/audited"
  git archive 9fb9497980021a71575a460ff528646c97df15d8 | tar -x -C "$evidence/audited"
  run paired python3 benchmarks/phase3-pair.py --baseline "$evidence/audited" --output "$evidence/paired"
fi
run diff git diff --check
printf 'Evidence: %s\n' "$evidence"
exit "$failed"
