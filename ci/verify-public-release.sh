#!/usr/bin/env bash
# Download public bytes from the stable GitHub Release, with a separate trust anchor.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
output=${1:?new external verification directory}
manifest_hash=${2:?SHA-256 of the prepublication SHA256SUMS}
[[ "$manifest_hash" =~ ^[a-f0-9]{64}$ ]]
mkdir "$output"
output=$(cd "$output" && pwd)
case "$(uname -sm)" in
  'Darwin arm64') target=aarch64-apple-darwin; platform=darwin-arm64 ;;
  'Linux x86_64') target=x86_64-unknown-linux-gnu; platform=linux-x64 ;;
  *) exit 1 ;;
esac
base=https://github.com/orivstelq/spoolstep/releases/download/v0.3.0
cd "$output"
curl --fail --silent --show-error --location --retry 2 -o SHA256SUMS "$base/SHA256SUMS"
printf '%s  SHA256SUMS\n' "$manifest_hash" | shasum -a 256 -c
while read -r digest filename; do
  [[ "$digest" =~ ^[a-f0-9]{64}$ && "$filename" =~ ^[A-Za-z0-9._-]+$ ]]
  curl --fail --silent --show-error --location --retry 2 -o "$filename" "$base/$filename"
done < SHA256SUMS
shasum -a 256 -c SHA256SUMS
python3 - "$root" <<'PY'
import json, subprocess, sys
report = json.load(open("manifest.json"))
assert report["version"] == "0.3.0"
assert report["commit"] == subprocess.check_output(["git", "-C", sys.argv[1], "rev-parse", "HEAD"], text=True).strip()
PY
tar -xzf "spoolstep-0.3.0-$target.tar.gz"
cli="$output/spoolstep-0.3.0-$target/spoolstep"
test -x "$cli"
test "$("$cli" --version)" = 'spoolstep 0.3.0'
(cd "spoolstep-0.3.0-$target" && shasum -a 256 -c SHA256SUMS)
"$cli" run "spoolstep-0.3.0-$target/examples/triangular.spool" --input 6 | diff -u <(printf '21\nResult 21\n') -
"$cli" validate "$output/shipping-failure.json" | grep -Fq '"status":"verified_match"'
mkdir rollback
old="spoolstep-0.2.0-$target"
for filename in "$old.tar.gz" "$old.tar.gz.sha256"; do
  curl --fail --silent --show-error --location --retry 2 -o "rollback/$filename" "https://github.com/orivstelq/spoolstep/releases/download/v0.2.0/$filename"
done
(cd rollback && shasum -a 256 -c "$old.tar.gz.sha256" && tar -xzf "$old.tar.gz")
mkdir "reinstall root"
cp "rollback/$old/spoolstep" "reinstall root/spoolstep"
test "$("reinstall root/spoolstep" --version)" = 'spoolstep 0.2.0'
"reinstall root/spoolstep" run "rollback/$old/examples/triangular.spool" --input 6 | diff -u <(printf '21\nResult 21\n') -
cp "$cli" "reinstall root/spoolstep"
test "$("reinstall root/spoolstep" --version)" = 'spoolstep 0.3.0'
cmp "$cli" "reinstall root/spoolstep"
mkdir adapters
tar -xzf "spoolstep-adapters-0.3.0-$target.tar.gz" -C adapters
test -x adapters/spoolstep-dap && test -x adapters/spoolstep-suite
mkdir -p investigation/vsix investigation/ci-fail/artifacts
cp "spoolstep-debugger-0.3.0-$platform.vsix" investigation/vsix/
cp shipping-failure.json investigation/ci-fail/artifacts/case-001.json
unzip -p "spoolstep-debugger-0.3.0-$platform.vsix" extension/bin/spoolstep-dap | cmp - adapters/spoolstep-dap
SPOOLSTEP_DAP="$output/adapters/spoolstep-dap" SPOOLSTEP_FAILURE_RECIPE="$output/shipping-failure.json" PHASE3_EVIDENCE_DIR="$output/protocol" node --test --test-concurrency=1 "$root/editor/tests/protocol.test.mjs"
if [[ "${VERIFY_PUBLIC_EDITOR:-1}" == 1 ]]; then
  bash "$root/ci/verify-editor-install.sh" "$output/investigation"
fi

if [[ "${VERIFY_PUBLIC_PAGES:-0}" == 1 ]]; then
  tar -xzf spoolstep-web-0.3.0.tar.gz
  mkdir live-site
  while IFS= read -r -d '' file; do
    name="${file#spoolstep-web/}"
    mkdir -p "live-site/$(dirname "$name")"
    curl --fail --silent --show-error --location --retry 2 -o "live-site/$name" "https://orivstelq.github.io/spoolstep/$name"
    cmp "$file" "live-site/$name"
  done < <(find spoolstep-web -type f -print0)
fi
