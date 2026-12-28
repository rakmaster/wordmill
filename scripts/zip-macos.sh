#!/usr/bin/env bash
# Package a built universal Wordmill.app as universal and single-architecture ZIPs.
set -euo pipefail

app=$1
archive_base=$2
executable="$app/Contents/MacOS/Wordmill"
universal="$archive_base-macos.zip"

# The linker's signature covers the binary alone. Seal the finished bundle
# after assembling its resources, then verify every architecture before zipping.
package_app() {
  local bundle=$1 zip=$2
  codesign --force --sign - "$bundle"
  codesign --verify --strict --all-architectures "$bundle"
  ditto -c -k --keepParent "$bundle" "$zip"
}

stage=$(mktemp -d "${TMPDIR:-/tmp}/wordmill-macos.XXXXXX")
trap 'rm -rf "$stage"' EXIT
native_app="$stage/Wordmill.app"
ditto "$app" "$native_app"
package_app "$native_app" "$universal"
native_executable="$native_app/Contents/MacOS/Wordmill"

for arch in arm64 x86_64; do
  lipo "$executable" -thin "$arch" -output "$native_executable"
  chmod +x "$native_executable"
  package_app "$native_app" "$archive_base-macos-$arch.zip"
done

echo "$universal"
