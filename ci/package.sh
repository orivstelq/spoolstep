#!/usr/bin/env bash
# Run from the checkout root with a native executable and a new output directory.
set -euo pipefail
binary=${1:?missing binary}
out=${2:?missing output directory}
case "$(uname -sm)" in
  'Darwin arm64') target=aarch64-apple-darwin; architecture='Mach-O 64-bit executable arm64' ;;
  'Linux x86_64') target=x86_64-unknown-linux-gnu; architecture='ELF 64-bit .*x86-64' ;;
  *) echo "Unexpected host architecture" >&2; exit 1 ;;
esac
test "$(rustc -vV | awk '/^host:/ {print $2}')" = "$target"
version=$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)
name=spoolstep-$version-$target
commit=$(git rev-parse HEAD)
test "$commit" = "${GITHUB_SHA:-$commit}"
work=$(mktemp -d "${RUNNER_TEMP:-target}/spoolstep.XXXXXXXX")
mkdir "$out" "$work/$name" "$work/check"
cp "$binary" "$work/$name/spoolstep"
cp -R LICENSE README.md CHANGELOG.md examples docs benchmarks "$work/$name/"
mkdir -p "$work/$name/tests/fixtures"
cp -R tests/fixtures/recipes "$work/$name/tests/fixtures/"
printf '%s\n' "$commit" > "$work/$name/COMMIT"
# COMMIT identifies the Git base. A local dirty candidate also needs its source identity.
if test -z "$(git status --porcelain=v1 --untracked-files=all)"; then source_status=clean; else source_status=dirty; fi
source_hash=$(git ls-files --cached --others --exclude-standard -z | LC_ALL=C sort -z | xargs -0 shasum -a 256 | shasum -a 256 | awk '{print $1}')
printf 'base_commit=%s\nworktree=%s\nmanifest_sha256=%s\n' "$commit" "$source_status" "$source_hash" > "$work/$name/SOURCE"
rustc -Vv > "$work/$name/TOOLCHAIN"
(
  cd "$work/$name"
  find . -type f ! -name SHA256SUMS -print | LC_ALL=C sort | while read -r path; do
    shasum -a 256 "$path"
  done > SHA256SUMS
)
# Fix archive metadata at creation time. Preserve each binary's exact bytes and
# executable mode. This makes independently built package archives comparable.
python3 - "$work/$name" "$out/$name.tar.gz" <<'PYARCHIVE'
import gzip
from pathlib import Path
import sys
import tarfile
source, destination = map(Path, sys.argv[1:])
with destination.open("wb") as raw:
    with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w|", format=tarfile.PAX_FORMAT) as tar:
            for path in (source, *sorted(source.rglob("*"))):
                name = str(Path(source.name) / path.relative_to(source))
                info = tar.gettarinfo(path, name)
                info.uid = info.gid = 0
                info.uname = info.gname = ""
                info.mtime = 1700000000
                info.mode = 0o755 if path.is_dir() or info.mode & 0o111 else 0o644
                if path.is_file():
                    with path.open("rb") as data:
                        tar.addfile(info, data)
                else:
                    tar.addfile(info)
PYARCHIVE
(
  cd "$out"
  shasum -a 256 "$name.tar.gz" | tee "$name.tar.gz.sha256"
  shasum -a 256 -c "$name.tar.gz.sha256"
)
tar -xzf "$out/$name.tar.gz" -C "$work/check"
cmp "$binary" "$work/check/$name/spoolstep"
cd "$work/check/$name"
shasum -a 256 -c SHA256SUMS
test "$(cat COMMIT)" = "$commit"
grep -Fxq "manifest_sha256=$source_hash" SOURCE
file spoolstep | grep -E "$architecture"
test "$(./spoolstep --version)" = "spoolstep $version"
./spoolstep run examples/intervals.spool --input 3,0,5,1,7,0,4 | diff -u <(printf '5\n7\n9\nResult 9\n') -
./spoolstep run examples/triangular.spool --input 6 | diff -u <(printf '21\nResult 21\n') -
./spoolstep run examples/replay.spool --input 500 | diff -u <(printf '45050\n80100\n105150\n120200\n125250\nResult 125250\n') -

# Check the executable and examples as shipped, without relying on Cargo.
replay=$(./spoolstep debug examples/replay.spool --input 500 --checkpoints <<'SESSION'
step 3500
heap @0
io
continue
seek 3500
heap @0
io
seek 0
watch main:1
continue
continue
reverse-continue
unwatch main:1
watch @0:0
continue
reverse-continue
seek 14062
io
SESSION
)
echo "$replay"
test "$(grep -Fxc 'Cells [27218, 27156]' <<<"$replay")" = 2
test "$(grep -Fxc 'Transcript [45050]' <<<"$replay")" = 2
for line in 'Seek 3500 | replayed 428' 'Watch main:1 (n) | 500 -> 499' \
    'Reverse watch main:1 (n) | 499 -> 500' 'Watch @0:0 | 500 -> 998' \
    'Reverse watch @0:0 | 998 -> 500' 'Transcript [45050, 80100, 105150, 120200, 125250]'; do
  grep -Fxq "$line" <<<"$replay"
done

eviction=$(printf 'continue\nhistory\nseek 0\nhistory\n' |
  ./spoolstep debug examples/replay.spool --input 1500 --checkpoints)
echo "$eviction"
grep -Fq 'Seek failed: step 0 evicted' <<<"$eviction"
test "$(grep -Fc 'Step 42152 | range 10240..=42152' <<<"$eviction")" = 2
test "$(sed -n '3p' <<<"$eviction")" = "$(sed -n '5p' <<<"$eviction")"

retry=$(printf 'continue\nio\nseek 12\ncontinue\nio\n' |
  ./spoolstep debug examples/intervals.spool --input 1,0 --checkpoints)
echo "$retry"
grep -Fq 'Seek failed: step 12 beyond newest accessible step 11' <<<"$retry"
grep -Fq 'Trap at line 12: recorded input exhausted' <<<"$retry"
diff -u <(sed -n '2,5p' <<<"$retry") <(sed -n '7,10p' <<<"$retry")

# Verify the portable recipe adapter as shipped.
./spoolstep validate tests/fixtures/recipes/replay-v1.json | grep -Fq '"status":"verified_match"'
./spoolstep validate tests/fixtures/recipes/trap-v1.json | grep -Fq '"kind":"trap"'

./spoolstep validate tests/fixtures/recipes/shipping-failure-v1.json | grep -Fq '"status":"verified_match"'
if ./spoolstep validate tests/fixtures/recipes/shipping-view-v1.json > "$work/view-only.json" 2>/dev/null; then
  echo "View-only recipe should not verify" >&2; exit 1
fi
grep -Fq '"status":"view_only"' "$work/view-only.json"
