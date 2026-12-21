#!/usr/bin/env bash
# Build Coppercraft in release and package it as target/Coppercraft.app,
# ad-hoc signed, then install a copy in ~/Applications.
#
#   scripts/bundle-macos.sh            build, bundle, sign, install
#   NO_INSTALL=1 scripts/bundle-macos.sh   skip the ~/Applications copy
#   RELEASE=1 scripts/bundle-macos.sh      plain app icon, no version stamp
#
# The menus, keymap and splash art are compiled into the binary, so the bundle
# needs no data files at run time. Resources holds the icon and brand assets.
#
# Opening a document: the app opens the path given as its first argument, so
# `open -a Coppercraft --args board.ccprj` works. Finder double-click sends an
# Apple event that winit does not pass on, so it starts the app without the file.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

# Dev builds are versioned by build date and time; the app reads
# COPPERCRAFT_VERSION at compile time (apps/coppercraft/build.rs).
version="${COPPERCRAFT_VERSION:-$(date +%Y.%m.%d.%H%M)}"
export COPPERCRAFT_VERSION="$version"

cargo build --release -p coppercraft -p coppercraft-cli

target="${CARGO_TARGET_DIR:-$root/target}"
app="$target/Coppercraft.app"
brand="$root/apps/coppercraft/assets/brand"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/brand/png"
cp "$target/release/coppercraft" "$target/release/coppercraft-cli" "$app/Contents/MacOS/"
# Dev builds stamp the build date and time on the app icon so installed
# copies can be told apart; releases use the committed icon as is.
stamped=""
if [ -z "${RELEASE:-}" ]; then
  iconset="$(mktemp -d)/Coppercraft.iconset"
  if python3 scripts/stamp_icon.py "$brand/png" "$version" "$iconset" &&
     iconutil -c icns "$iconset" -o "$app/Contents/Resources/Coppercraft.icns"; then
    stamped=1
  else
    echo "icon stamp failed, using the plain icon" >&2
  fi
  rm -rf "$(dirname "$iconset")"
fi
[ -n "$stamped" ] || cp "$brand/Coppercraft.icns" "$app/Contents/Resources/"
cp "$brand"/*.svg "$brand/splash_render.png" "$app/Contents/Resources/brand/"
cp "$brand"/png/*.png "$app/Contents/Resources/brand/png/"
# One Finder icon per document type, made by scripts/doctype_icons.py.
cp "$root"/apps/coppercraft/assets/doctypes/icns/*.icns "$app/Contents/Resources/"

doctype() { # ext name uti icon
  cat <<EOF
    <dict>
      <key>CFBundleTypeName</key><string>$2</string>
      <key>CFBundleTypeRole</key><string>Editor</string>
      <key>CFBundleTypeIconFile</key><string>$4</string>
      <key>LSHandlerRank</key><string>Owner</string>
      <key>LSItemContentTypes</key><array><string>$3</string></array>
      <key>CFBundleTypeExtensions</key><array><string>$1</string></array>
    </dict>
EOF
}
utitype() { # ext name uti icon
  cat <<EOF
    <dict>
      <key>UTTypeIdentifier</key><string>$3</string>
      <key>UTTypeDescription</key><string>$2</string>
      <key>UTTypeIconFile</key><string>$4</string>
      <key>UTTypeConformsTo</key><array><string>public.text</string><string>public.data</string></array>
      <key>UTTypeTagSpecification</key><dict><key>public.filename-extension</key><array><string>$1</string></array></dict>
    </dict>
EOF
}
types=("ccprj|CopperCraft Project|com.coppercraft.project|project"
       "ccsch|CopperCraft Schematic|com.coppercraft.schematic|schematic"
       "ccpcb|CopperCraft PCB|com.coppercraft.pcb|pcb"
       "ccoutjob|CopperCraft Output Job|com.coppercraft.outjob|outjob"
       "ccrules|CopperCraft Design Rules|com.coppercraft.rules|rules"
       "ccsheet|CopperCraft Sheet Template|com.coppercraft.sheet-template|sheet"
       "cclib|CopperCraft Library|com.coppercraft.library|library")
docs=""; utis=""
for t in "${types[@]}"; do
  IFS='|' read -r ext name uti icon <<<"$t"
  docs+="$(doctype "$ext" "$name" "$uti" "$icon")"$'\n'
  utis+="$(utitype "$ext" "$name" "$uti" "$icon")"$'\n'
done

cat >"$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>CopperCraft</string>
  <key>CFBundleDisplayName</key><string>CopperCraft</string>
  <key>CFBundleIdentifier</key><string>com.coppercraft.app</string>
  <key>CFBundleExecutable</key><string>coppercraft</string>
  <key>CFBundleIconFile</key><string>Coppercraft</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>NSHumanReadableCopyright</key><string>CopperCraft contributors, GPL-3.0-or-later</string>
  <key>CFBundleDocumentTypes</key>
  <array>
$docs  </array>
  <key>UTExportedTypeDeclarations</key>
  <array>
$utis  </array>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist" >/dev/null

codesign --force --sign - "$app/Contents/MacOS/coppercraft-cli"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "built $app ($version)"

if [ -z "${NO_INSTALL:-}" ]; then
  dest="$HOME/Applications/Coppercraft.app"
  mkdir -p "$HOME/Applications"
  rm -rf "$dest"
  ditto "$app" "$dest"
  touch "$dest" # Finder and the Dock cache icons by bundle date
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$dest" || true
  echo "installed $dest"
fi
