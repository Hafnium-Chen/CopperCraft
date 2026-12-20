#!/usr/bin/env bash
# Build Coppercraft in release and package it as target/Coppercraft.app,
# ad-hoc signed, then install a copy in ~/Applications.
#
#   scripts/bundle-macos.sh            build, bundle, sign, install
#   NO_INSTALL=1 scripts/bundle-macos.sh   skip the ~/Applications copy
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

version="$(awk '/^\[workspace.package\]/{w=1;next} /^\[/{w=0} w && /^version/{gsub(/[" ]/,"",$0); sub(/version=/,""); print; exit}' Cargo.toml)"
[ -n "$version" ] || { echo "could not read [workspace.package] version from Cargo.toml" >&2; exit 1; }

cargo build --release -p coppercraft -p coppercraft-cli

target="${CARGO_TARGET_DIR:-$root/target}"
app="$target/Coppercraft.app"
brand="$root/apps/coppercraft/assets/brand"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/brand/png"
cp "$target/release/coppercraft" "$target/release/coppercraft-cli" "$app/Contents/MacOS/"
cp "$brand/Coppercraft.icns" "$app/Contents/Resources/"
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
types=("ccprj|Coppercraft Project|com.coppercraft.project|project"
       "ccsch|Coppercraft Schematic|com.coppercraft.schematic|schematic"
       "ccpcb|Coppercraft PCB|com.coppercraft.pcb|pcb"
       "ccoutjob|Coppercraft Output Job|com.coppercraft.outjob|outjob"
       "ccrules|Coppercraft Design Rules|com.coppercraft.rules|rules"
       "ccsheet|Coppercraft Sheet Template|com.coppercraft.sheet-template|sheet"
       "cclib|Coppercraft Library|com.coppercraft.library|library")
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
  <key>CFBundleName</key><string>Coppercraft</string>
  <key>CFBundleDisplayName</key><string>Coppercraft</string>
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
  <key>NSHumanReadableCopyright</key><string>Coppercraft contributors, GPL-3.0-or-later</string>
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
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$dest" || true
  echo "installed $dest"
fi
