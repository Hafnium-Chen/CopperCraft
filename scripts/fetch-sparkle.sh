#!/usr/bin/env bash
# Use the same verified Sparkle distribution for the runtime and release signing tools.
set -euo pipefail
dest="${1:?provide an empty destination directory}"
version=2.9.6
sha256=52bf9e88cdd972fc0c81501377a880e90d47031bd8ca5462488f843e2609e192
archive="$dest/Sparkle.tar.xz"
mkdir -p "$dest"
curl --fail --silent --show-error --location --retry 3 \
  "https://github.com/sparkle-project/Sparkle/releases/download/$version/Sparkle-$version.tar.xz" -o "$archive"
printf '%s  %s\n' "$sha256" "$archive" | shasum -a 256 -c
tar -xf "$archive" -C "$dest"
