#!/usr/bin/env bash
# Stage the sample and an actual .crate archive in an independent directory.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
archive=${1:?supply the packaged spoolstep-0.3.0.crate}
archive=$(cd "$(dirname "$archive")" && pwd)/$(basename "$archive")
work=${2:-$(mktemp -d "${TMPDIR:-/tmp}/spoolstep-consumer.XXXXXXXX")}
mkdir -p "$work"
work=$(cd "$work" && pwd)
case "$work/" in "$root/"*) echo 'Consumer staging must be outside the Spoolstep checkout.' >&2; exit 1;; esac
mkdir "$work/candidate" "$work/consumer"
tar -xzf "$archive" -C "$work/candidate"
cp -R "$root/consumer/src" "$root/consumer/rules" "$root/consumer/Cargo.toml" "$root/consumer/Cargo.lock" "$root/consumer/ci-pass.json" "$root/consumer/ci-fail.json" "$work/consumer/"
printf '%s\n' "$work/consumer"
