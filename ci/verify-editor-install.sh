#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
output=${1:?qualification output directory}
output=$(cd "$output" && pwd)
vsix=$(find "$output/vsix" -maxdepth 1 -name '*.vsix' -print)
test -f "$vsix"
recipe="$output/ci-fail/artifacts/case-001.json"
profile="$output/editor profile"
extensions="$output/editor extensions"
workspace="$output/editor workspace"
mkdir -p "$profile/User" "$extensions" "$workspace"
cat > "$profile/User/settings.json" <<'JSON'
{"telemetry.telemetryLevel":"off","update.mode":"none","extensions.autoUpdate":false,"extensions.autoCheckUpdates":false,"workbench.enableExperiments":false,"window.restoreWindows":"none","workbench.startupEditor":"none","security.workspace.trust.enabled":false}
JSON
code_command=( "${SPOOLSTEP_CODE:-code}" )
if [[ "$(uname -s)" == Linux ]]; then code_command=(xvfb-run -a "${code_command[@]}"); fi
"${code_command[@]}" --version
"${code_command[@]}" --user-data-dir "$profile" --extensions-dir "$extensions" --install-extension "$vsix" --force
"${code_command[@]}" --user-data-dir "$profile" --extensions-dir "$extensions" --install-extension "$vsix" --force
installed=$(find "$extensions" -path '*/bin/spoolstep-dap' -type f -print)
test -x "$installed"
unzip -p "$vsix" extension/bin/spoolstep-dap | cmp - "$installed"
host_command=("${code_command[@]}")
if [[ "$(uname -s)" == Linux ]]; then
  # The CLI can detach from Xvfb before the extension test writes its report.
  # Keep the actual Electron executable and the virtual display in the foreground.
  editor_binary="$(dirname "${SPOOLSTEP_CODE:?provide the pinned Linux Code CLI}")/../code"
  test -x "$editor_binary"
  host_command=(xvfb-run -a "$editor_binary" --verbose)
fi
env SPOOLSTEP_FAILURE_RECIPE="$recipe" SPOOLSTEP_HOST_REPORT="$output/editor-host.json" "${host_command[@]}" --new-window --wait --user-data-dir "$profile" --extensions-dir "$extensions" --extensionDevelopmentPath "$root/editor/tests/host" --extensionTestsPath "$root/editor/tests/host/run.cjs" --skip-welcome --skip-release-notes --disable-workspace-trust "$workspace"
python3 - "$output/editor-host.json" <<'PY'
import json, sys
report = json.load(open(sys.argv[1]))
assert report["status"] == "passed" and report["extensionVersion"] == "0.3.0"
assert report["step"] == "10" and report["coordinate"]["line"] == 6
print(json.dumps(report))
PY
