#!/usr/bin/env bash
# Known security holes, licences and sources (cargo-deny), and dependencies nothing uses (cargo-machete).
set -euo pipefail
cd "$(dirname "$0")/../.."
get() {
  local archive; archive=$(mktemp)
  curl --proto '=https' --tlsv1.2 -fsSL -o "$archive" "$1"
  echo "$2  $archive" | sha256sum --check
  tar -xzf "$archive" -C "$HOME/.cargo/bin" --strip-components=1 --wildcards "*/$3"
  rm -f "$archive"
}
get https://github.com/EmbarkStudios/cargo-deny/releases/download/0.22.3/cargo-deny-0.22.3-x86_64-unknown-linux-musl.tar.gz \
  f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c cargo-deny
get https://github.com/bnjbvr/cargo-machete/releases/download/v0.10.1/cargo-machete-v0.10.1-x86_64-unknown-linux-musl.tar.gz \
  785d381985140ffa172246d82089adeb7f2eb9c774d961c48f77a4494023afb5 cargo-machete
status=0
cargo deny --locked check || status=1
cargo machete || status=1
exit "$status"
