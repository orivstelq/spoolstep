#!/usr/bin/env bash
set -euo pipefail
destination=${1:?new Firefox tools directory}
mkdir "$destination"
destination=$(cd "$destination" && pwd)
test "$(uname -sm)" = 'Linux x86_64'
cd "$destination"
curl --fail --silent --show-error --location --retry 2 -o firefox.tar.xz https://download-installer.cdn.mozilla.net/pub/firefox/releases/162.0.2/linux-x86_64/en-US/firefox-162.0.2.tar.xz
curl --fail --silent --show-error --location --retry 2 -o geckodriver.tar.gz https://github.com/mozilla/geckodriver/releases/download/v0.36.0/geckodriver-v0.36.0-linux64.tar.gz
printf '%s  firefox.tar.xz\n' 838bb64bf6d99e525fcff914ee0cbfe3a27c2644299eb1af717a50a6653301abf3f92d65c7ec8ef74b9c54c32cb9d01bfdb7eac14c02bc56a6804c6ac79b39aa | shasum -a 512 -c
printf '%s  geckodriver.tar.gz\n' 0bde38707eb0a686a20c6bd50f4adcc7d60d4f73c60eb83ee9e0db8f65823e04 | shasum -a 256 -c
tar -xJf firefox.tar.xz
tar -xzf geckodriver.tar.gz
./firefox/firefox --version
./geckodriver --version
