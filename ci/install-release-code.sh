#!/usr/bin/env bash
# Install the pinned official editor into a new runner-local directory.
set -euo pipefail
destination=${1:?new editor directory}
mkdir "$destination"
destination=$(cd "$destination" && pwd)
case "$(uname -sm)" in
  'Darwin arm64') platform=darwin-arm64; checksum=c802ae7f615d363eb5c1b7e69618b8abf5d7423be6cf513966054431a018e643 ;;
  'Linux x86_64') platform=linux-x64; checksum=c1deb877948ed2fc6245ed022871e965c75111387ca7a379006008d5386e8255 ;;
  *) exit 1 ;;
esac
curl --fail --silent --show-error --location --retry 2 --output "$destination/archive" "https://update.code.visualstudio.com/1.151.1/$platform/stable"
printf '%s  %s\n' "$checksum" "$destination/archive" | shasum -a 256 -c >&2
if [[ "$platform" = darwin-arm64 ]]; then
  ditto -x -k "$destination/archive" "$destination"
  executable="$destination/Visual Studio Code.app/Contents/Resources/app/bin/code"
else
  tar -xzf "$destination/archive" -C "$destination"
  if [[ "${GITHUB_ACTIONS:-}" = true ]]; then
    # The verified vendor tarball's sandbox helper needs its prescribed ownership
    # and mode on the isolated hosted Linux runner. Keep sandboxing enabled.
    sandbox="$destination/VSCode-linux-x64/chrome-sandbox"
    test -f "$sandbox" && test ! -L "$sandbox"
    sudo chown root:root "$sandbox"
    sudo chmod 4755 "$sandbox"
  fi
  executable="$destination/VSCode-linux-x64/bin/code"
fi
test -x "$executable"
printf '%s\n' "$executable"
