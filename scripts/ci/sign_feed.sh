#!/usr/bin/env bash
# Sign the packages in a folder and write its signed appcast.xml, on a Mac.
#   SPARKLE_SIGNING_KEY=... DOWNLOADS_URL=... TAG=v0.1.2 scripts/ci/sign_feed.sh dist
set -euo pipefail
dist="${1:?name the folder with the packages}"
: "${SPARKLE_SIGNING_KEY:?the signing key is missing}" "${DOWNLOADS_URL:?}" "${TAG:?}"
key="$SPARKLE_SIGNING_KEY"
unset SPARKLE_SIGNING_KEY
scripts="$(cd "$(dirname "$0")/.." && pwd)"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sparkle="${SPARKLE_DIR:-}"
if [ -z "$sparkle" ]; then
  sparkle="$work/sparkle"
  bash "$scripts/fetch-sparkle.sh" "$sparkle"
fi
umask 077
printf '%s' "$key" >"$work/key"
umask 022

shopt -s nullglob
macs=("$dist"/*-macos-universal.zip)
if [ "${#macs[@]}" != 1 ]; then
  echo "$dist must hold one Mac archive, whose app says which key and build this is" >&2
  exit 1
fi
unzip -p "${macs[0]}" '*.app/Contents/Info.plist' -x '*/Frameworks/*' >"$work/Info.plist"
xcrun swift "$scripts/verify-sparkle-key.swift" "$work/key" "$(plutil -extract SUPublicEDKey raw "$work/Info.plist")"

packages=()
for file in "${macs[0]}" "$dist"/*-windows-x64-Setup.exe "$dist"/*-linux-amd64.deb; do
  signature=$("$sparkle/bin/sign_update" --ed-key-file "$work/key" -p "$file")
  "$sparkle/bin/sign_update" --verify --ed-key-file "$work/key" "$file" "$signature"
  packages+=("$file=$signature")
done
python3 "$scripts/sparkle-appcast.py" "$work/Info.plist" "$DOWNLOADS_URL/releases/download/$TAG" "$dist/appcast.xml" "${packages[@]}"
"$sparkle/bin/sign_update" --ed-key-file "$work/key" "$dist/appcast.xml"
"$sparkle/bin/sign_update" --verify --ed-key-file "$work/key" "$dist/appcast.xml"
