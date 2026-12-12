#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
mode=${1:-release}
cargo build --locked --profile "${mode/debug/dev}" --bins --features pipeline
version=$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)
build=$(awk -F. '{print $1*1000000 + $2*1000 + $3}' <<< "$version")
mkdir -p dist
stage=$(mktemp -d "$PWD/dist/.bundle.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
app="$stage/叙炉.app"
mkdir -p "$app/Contents/"{MacOS,Resources}
cp -R cloud "$app/Contents/Resources/"
install -m 644 assets/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"
if [[ -n "${FORGE_NOTICES:-}" ]]; then
    install -m 644 "$FORGE_NOTICES" "$app/Contents/Resources/THIRD-PARTY-NOTICES.txt"
fi
for bin in forge-studio forge-mcp forge-pipeline; do
    install -m 755 "${CARGO_TARGET_DIR:-target}/$mode/$bin" "$app/Contents/MacOS/$bin"
done
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>叙炉</string>
<key>CFBundleDisplayName</key><string>叙炉</string>
<key>CFBundleIdentifier</key><string>local.forgestudio.desktop</string>
<key>CFBundleExecutable</key><string>forge-studio</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$build</string>
<key>NSHighResolutionCapable</key><true/>
<key>CFBundleIconFile</key><string>AppIcon.icns</string>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --deep --sign - "$app"
codesign --verify --deep --strict "$app"
if [[ -e dist/叙炉.app ]]; then mv dist/叙炉.app "$stage/previous.app"; fi
mv "$app" dist/
echo "$PWD/dist/叙炉.app"
if [[ "${2:-}" == --dmg ]]; then
    dmg="ForgeStudio-macOS-$(uname -m).dmg"
    dmgbuild -s scripts/dmg_settings.py 叙炉 "$stage/$dmg"
    hdiutil verify "$stage/$dmg"
    mv "$stage/$dmg" dist/
    echo "$PWD/dist/$dmg"
fi
