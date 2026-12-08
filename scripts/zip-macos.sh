#!/usr/bin/env bash
# Package a built universal Wordmill.app as universal and single-architecture ZIPs.
set -euo pipefail

app=$1
archive_base=$2
executable="$app/Contents/MacOS/Wordmill"
universal="$archive_base-macos.zip"

# Package the unmodified app for the existing universal download.
ditto -c -k --keepParent "$app" "$universal"

stage=$(mktemp -d "${TMPDIR:-/tmp}/wordmill-macos.XXXXXX")
trap 'rm -rf "$stage"' EXIT
native_app="$stage/Wordmill.app"
ditto "$app" "$native_app"
native_executable="$native_app/Contents/MacOS/Wordmill"

for arch in arm64 x86_64; do
  lipo "$executable" -thin "$arch" -output "$native_executable"
  chmod +x "$native_executable"
  ditto -c -k --keepParent "$native_app" "$archive_base-macos-$arch.zip"
done

echo "$universal"
