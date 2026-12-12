#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
mode=${1:-release}
cargo build --profile "${mode/debug/dev}" --bins --features pipeline
app="$PWD/dist/叙炉.app"
mkdir -p "$app/Contents/"{MacOS,Resources}
cp -R cloud "$app/Contents/Resources/"
for bin in forge-studio forge-mcp forge-pipeline; do
    install -m 755 "target/$mode/$bin" "$app/Contents/MacOS/$bin"
done
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>叙炉</string>
<key>CFBundleDisplayName</key><string>叙炉</string>
<key>CFBundleIdentifier</key><string>local.forgestudio.desktop</string>
<key>CFBundleExecutable</key><string>forge-studio</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>NSHighResolutionCapable</key><true/>
<key>CFBundleIconFile</key><string>AppIcon</string>
</dict></plist>
PLIST
if [[ -f assets/AppIcon.icns ]]; then cp assets/AppIcon.icns "$app/Contents/Resources/"; fi
codesign --force --deep --sign - "$app"
echo "$app"
