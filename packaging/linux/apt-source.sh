#!/usr/bin/env bash
# Usage: COPPERCRAFT_CHANNEL=staging|main DOWNLOADS_ADDRESS=https://... packaging/linux/apt-source.sh <package root>
#
# Makes the Debian package bring its own updates: it adds CopperCraft's apt repository, so the system's
# updater offers new versions as it does for other software. The repository is signed; its public key is
# the file named below. Without that file a beta is packaged without updates, and a release fails.
set -euo pipefail
cd "$(dirname "$0")"
key=coppercraft-archive-keyring.asc
package=$1 channel=${COPPERCRAFT_CHANNEL:-}

if [ -z "$channel" ]; then
  echo "This build is on no channel, so the package adds no apt source."
  exit
fi
if [ ! -s "$key" ]; then
  if [ "$channel" = main ]; then
    echo "::error::packaging/linux/$key is missing. It is the public key of the apt repository, and a release needs it."
    exit 1
  fi
  echo "::warning::packaging/linux/$key is missing, so this package adds no apt source and does not update itself."
  exit
fi

mkdir -p "$package/usr/share/keyrings" "$package/usr/share/coppercraft"
install -m644 "$key" "$package/usr/share/keyrings/$key"
cat > "$package/usr/share/coppercraft/apt.sources" <<SOURCE
# Updates for CopperCraft. The package keeps this file up to date until you change or delete it.
# For the other channel, write staging or main in the Suites line.
Types: deb
URIs: ${DOWNLOADS_ADDRESS:?}/
Suites: $channel/
Architectures: amd64
Signed-By: /usr/share/keyrings/$key
SOURCE
chmod 644 "$package/usr/share/coppercraft/apt.sources"
install -m755 postinst postrm "$package/DEBIAN/"
# What the app's Update button runs, as root and only after the password.
mkdir -p "$package/usr/lib/coppercraft" "$package/usr/share/polkit-1/actions"
install -m755 update "$package/usr/lib/coppercraft/update"
install -m644 app.coppercraft.update.policy "$package/usr/share/polkit-1/actions/"
cat >> "$package/DEBIAN/control" <<'CONTROL'
 .
 Installing this package adds the CopperCraft apt repository to
 /etc/apt/sources.list.d/coppercraft.sources, so that updates arrive with those
 of the system. Delete that file to stop them. Removing the package removes it.
CONTROL
echo "The package adds the $channel apt repository."
