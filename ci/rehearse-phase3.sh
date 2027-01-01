#!/usr/bin/env bash
# Clean, separate package builds. All installations use isolated local roots.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
evidence=${1:?supply a new evidence directory}
mkdir -p "$evidence"
evidence=$(cd "$evidence" && pwd)
if [[ -e "$evidence/round-a" || -e "$evidence/round-b" ]]; then echo 'Clean rehearsal output already exists' >&2; exit 1; fi
version=0.3.0
for round in a b; do
  available=$(df -Pk "$root" | awk 'NR==2{print $4}')
  minimum=39062500
  # Hosted standard runners use ephemeral runner storage, separate from the Mac.
  if [[ "${GITHUB_ACTIONS:-}" = true ]]; then minimum=4194304; fi
  if [[ "$available" -lt "$minimum" ]]; then echo "BLOCKED: insufficient free storage at round $round" >&2; exit 3; fi
  work=$(mktemp -d "${TMPDIR:-/tmp}/spoolstep-phase3-$round.XXXXXXXX")
  work=$(cd "$work" && pwd -P)
  logs="$evidence/round-$round"; mkdir "$logs" "$work/source" "$work/artifacts"; printf '%s\n' "$work" > "$logs/work-directory.txt"
  python3 - "$root" "$work/source" <<'PY'
import hashlib, pathlib, shutil, subprocess, sys
root, out = map(pathlib.Path,sys.argv[1:]); names=set(subprocess.check_output(['git','ls-files','-z'],cwd=root).split(b'\0')+subprocess.check_output(['git','ls-files','--others','--exclude-standard','-z'],cwd=root).split(b'\0'))
for name in sorted(names):
    if not name: continue
    path=name.decode(); destination=out/path; destination.parent.mkdir(parents=True,exist_ok=True); shutil.copy2(root/path,destination)
PY
  (
    cd "$work/source"
    export SOURCE_DATE_EPOCH=1700000000
    export RUSTFLAGS="--remap-path-prefix=$work=/spoolstep-clean"
    cargo package --locked --offline --allow-dirty --no-verify --target-dir "$work/target"
    archive="$work/target/package/spoolstep-$version.crate"
    sample=$(bash consumer/stage.sh "$archive" "$work/consumer-stage")
    cargo install --offline --locked --path "$work/consumer-stage/candidate/spoolstep-$version" --root "$work/install" --target-dir "$work/target"
    cargo run --release --offline --locked --manifest-path "$sample/Cargo.toml" --target-dir "$work/target" -- --export "$work/artifacts/consumer.json" > "$work/artifacts/consumer-report.txt"
    python3 ci/repro-adapters.py "$work/adapter-release" --single
    cli="$work/install/bin/spoolstep"; suite="$work/adapter-release/spoolstep-suite"; dap="$work/adapter-release/spoolstep-dap"
    "$cli" --version > "$work/artifacts/version.txt"
    "$cli" run examples/triangular.spool --input 6 > "$work/artifacts/triangular.txt"
    "$cli" run examples/intervals.spool --input 3,0,5,1,7,0,4 > "$work/artifacts/intervals.txt"
    "$cli" run examples/replay.spool --input 500 > "$work/artifacts/replay.txt"
    "$suite" consumer/ci-pass.json > "$work/artifacts/ci-pass.json"
    set +e; "$suite" consumer/ci-fail.json --export full --artifacts "$work/ci-failure" > "$work/artifacts/ci-fail.json"; failure=$?; set -e; test "$failure" = 1
    cmp "$work/artifacts/consumer.json" "$work/ci-failure/case-001.json"
    "$cli" validate "$work/artifacts/consumer.json" > "$work/artifacts/native-replay.json"
    "$suite" tests/fixtures/corpus.json > "$work/artifacts/corpus.json"
    node editor/package.mjs "$work/vsix" "$dap"
    node web/build.mjs
    node --input-type=module - "$work/source/web/dist" <<'JS'
import {readFileSync} from 'node:fs'; import {join} from 'node:path'; import {pathToFileURL} from 'node:url'; import assert from 'node:assert/strict';
const dist=process.argv[2];const {EngineBridge}=await import(pathToFileURL(join(dist,'bridge.js')));const {instance}=await WebAssembly.instantiate(readFileSync(join(dist,'engine.wasm')),{});const e=new EngineBridge(instance);let r=e.call({op:'open_recipe',recipe:readFileSync(join(dist,'fixtures/shipping-failure-v1.json'),'utf8')});while(r.status==='running')r=e.call({op:'poll'});assert.equal(r.status,'verified_match');assert.equal(r.snapshot.step,'10');assert.equal(r.snapshot.last_store.line,6);console.log('clean static recipe verified');
JS
    cp "$archive" "$work/artifacts/"; cp "$cli" "$suite" "$dap" "$work/artifacts/"; cp "$work/vsix/"*.vsix "$work/artifacts/"; cp -R web/dist "$work/artifacts/web"
    (cd "$root"; RUNNER_TEMP="$work" bash ci/package.sh "$cli" "$work/native-archive")
    cp "$work/native-archive/"*.tar.gz "$work/native-archive/"*.sha256 "$work/artifacts/"
    cp -R "$work/artifacts/." "$logs/"
    (cd "$logs"; find . -type f ! -name 'work-directory.txt' ! -name 'build.log' ! -name 'manifest.sha256' -print0 | LC_ALL=C sort -z | xargs -0 shasum -a 256) > "$logs/manifest.sha256"
    if [[ "$round" = a ]]; then
      cargo install --offline --locked --force --path "$work/consumer-stage/candidate/spoolstep-$version" --root "$work/rollback-install" --target-dir "$work/target"
      "$work/rollback-install/bin/spoolstep" --version
      mkdir "$work/audited"; git -C "$root" archive 9fb9497980021a71575a460ff528646c97df15d8 | tar -x -C "$work/audited"
      cargo install --offline --locked --force --path "$work/audited" --root "$work/rollback-install" --target-dir "$work/target"
      test "$("$work/rollback-install/bin/spoolstep" --version)" = 'spoolstep 0.2.0'
      "$work/rollback-install/bin/spoolstep" run "$work/audited/examples/triangular.spool" --input 6 | diff -u <(printf '21\nResult 21\n') -
      cargo install --offline --locked --force --path "$work/consumer-stage/candidate/spoolstep-$version" --root "$work/rollback-install" --target-dir "$work/target"
      test "$("$work/rollback-install/bin/spoolstep" --version)" = "spoolstep $version"
      echo 'PASS isolated install, rollback to 0.2.0, reinstall candidate' > "$evidence/rollback.txt"
    fi
  ) > "$logs/build.log" 2>&1
  echo "PASS round $round"
done
if diff -u -L round-a -L round-b "$evidence/round-a/manifest.sha256" "$evidence/round-b/manifest.sha256" > "$evidence/manifest-diff.txt"; then echo 'PASS all artifact content checksums match' | tee "$evidence/comparison.txt"; else echo 'FAIL artifacts differ, see manifest-diff.txt' | tee "$evidence/comparison.txt"; cat "$evidence/manifest-diff.txt"; python3 ci/wasm-sections.py "$evidence/round-a/web/engine.wasm" "$evidence/round-b/web/engine.wasm"; exit 1; fi
