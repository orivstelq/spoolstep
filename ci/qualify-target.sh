#!/usr/bin/env bash
# Native release qualification for the selected, already installed toolchain.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
output=${1:?new evidence directory outside the checkout}
mkdir -p "$output"
output=$(cd "$output" && pwd)
rustc -Vv
cargo -V
uname -sm
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo test --release --locked
cargo doc --locked --no-deps
cargo build --release --locked
cargo test --locked --no-default-features
cargo clippy --all-targets --locked --no-default-features -- -D warnings
cargo tree --locked --no-default-features
for component in adapters/native web/engine; do
  manifest="$component/Cargo.toml"
  cargo fmt --manifest-path "$manifest" -- --check
  cargo clippy --manifest-path "$manifest" --all-targets --locked -- -D warnings
  cargo test --manifest-path "$manifest" --locked
  cargo test --manifest-path "$manifest" --release --locked
  cargo doc --manifest-path "$manifest" --locked --no-deps
  cargo build --manifest-path "$manifest" --release --locked
done
cargo build --manifest-path web/engine/Cargo.toml --target wasm32-unknown-unknown --release --locked
cargo package --locked --offline --allow-dirty --no-verify
sample=$(bash consumer/stage.sh target/package/spoolstep-0.3.0.crate "$output/independent consumer")
cargo fmt --manifest-path "$sample/Cargo.toml" -- --check
cargo clippy --manifest-path "$sample/Cargo.toml" --all-targets --locked -- -D warnings
cargo test --manifest-path "$sample/Cargo.toml" --locked
cargo test --manifest-path "$sample/Cargo.toml" --release --locked
cargo doc --manifest-path "$sample/Cargo.toml" --locked --no-deps
cargo build --manifest-path "$sample/Cargo.toml" --release --locked
cargo run --manifest-path "$sample/Cargo.toml" --release --locked -- --export "$output/consumer.json"
cargo install --offline --locked --path . --root "$output/native install" --target-dir "$root/target"
cli="$output/native install/bin/spoolstep"
bash ci/package.sh "$cli" "$output/native-archive"
suite="$root/adapters/native/target/release/spoolstep-suite"
dap="$root/adapters/native/target/release/spoolstep-dap"
if [[ "${QUALIFY_REPRODUCIBLE:-0}" == 1 ]]; then
  python3 ci/repro-adapters.py "$output/repro"
  suite="$output/repro/spoolstep-suite"
  dap="$output/repro/spoolstep-dap"
  node editor/package.mjs "$output/vsix-a" "$output/repro/round a/target/release/spoolstep-dap"
  node editor/package.mjs "$output/vsix-b" "$output/repro/round b/target/release/spoolstep-dap"
  cmp "$output/vsix-a/"*.vsix "$output/vsix-b/"*.vsix
fi
(cd "$sample" && SPOOLSTEP_SUITE="$suite" bash "$root/ci/run-suite.sh" ci-pass.json "$output/ci-pass" none)
set +e
(cd "$sample" && SPOOLSTEP_SUITE="$suite" bash "$root/ci/run-suite.sh" ci-fail.json "$output/ci-fail" full)
failure=$?
(cd "$sample" && SPOOLSTEP_SUITE="$suite" bash "$root/ci/run-suite.sh" ci-fail.json "$output/ci-redacted" redacted)
redacted=$?
set -e
test "$failure" = 1
test "$redacted" = 1
recipe="$output/ci-fail/artifacts/case-001.json"
cmp "$output/consumer.json" "$recipe"
"$cli" validate "$recipe"
"$suite" tests/fixtures/corpus.json
SPOOLSTEP_DAP="$dap" SPOOLSTEP_FAILURE_RECIPE="$recipe" PHASE3_EVIDENCE_DIR="$output/protocol" node --test --test-concurrency=1 editor/tests/protocol.test.mjs
node editor/package.mjs "$output/vsix" "$dap"
git diff --check
