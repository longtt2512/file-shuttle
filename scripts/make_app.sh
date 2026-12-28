#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."

APP="File Shuttle.app"
BUNDLE_ID="com.fileshuttle.app"
VERSION=$(awk -F '"' '/^version = "/ {print $2; exit}' Cargo.toml)
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]

stage=$(mktemp -d "$PWD/.shuttle-build.XXXXXX")
sign_dir=""
cleanup() {
    if [[ -n "$sign_dir" ]]; then
        rm -rf "$sign_dir"
    fi
    if [[ -d "$stage/previous.app" && ! -e "$APP" ]]; then
        mv "$stage/previous.app" "$APP" || return
    fi
    rm -rf "$stage"
}
trap cleanup EXIT

cargo build --locked --release --bin file-shuttle --message-format=json-render-diagnostics > "$stage/build.jsonl"
binary=$(/usr/bin/python3 - "$stage/build.jsonl" <<'PY'
import json, sys
with open(sys.argv[1]) as build:
    for line in build:
        event = json.loads(line)
        if event.get("executable") and event["target"]["name"] == "file-shuttle":
            print(event["executable"])
            break
    else:
        sys.exit("Không tìm thấy bản dựng file-shuttle")
PY
)

# A synced project can receive Finder metadata while codesign is running.
sign_dir=$(mktemp -d -t file-shuttle-sign)
bundle="$sign_dir/$APP"
contents="$bundle/Contents"
icons="$sign_dir/AppIcon.iconset"
mkdir -p "$contents/MacOS" "$contents/Resources" "$icons"
install -m 755 "$binary" "$contents/MacOS/file-shuttle"
cp assets/Inter-OFL.txt "$contents/Resources/"
mkdir -p "$contents/Resources/"{en,vi}.lproj
cat > "$contents/Resources/en.lproj/InfoPlist.strings" <<'EOF'
"NSLocalNetworkUsageDescription" = "File Shuttle uses the local network to pair with Android devices and transfer files over Wi-Fi.";
EOF
cat > "$contents/Resources/vi.lproj/InfoPlist.strings" <<'EOF'
"NSLocalNetworkUsageDescription" = "File Shuttle dùng mạng cục bộ để ghép đôi và truyền tệp với thiết bị Android qua Wi-Fi.";
EOF

# Finder on macOS 26 adds a white tile to the small 1x entries.
# Use the pixel-aligned 2x artwork for both display scales.
cp assets/AppIcon32.png "$icons/icon_16x16@2x.png"
cp assets/AppIcon64.png "$icons/icon_32x32@2x.png"
for size in 128 256 512; do
    stem="$icons/icon_${size}x${size}"
    retina=$((size * 2))
    sips -z "$size" "$size" assets/AppIcon.png --out "$stem.png" >/dev/null
    sips -z "$retina" "$retina" assets/AppIcon.png --out "$stem@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$contents/Resources/AppIcon.icns"

cat > "$contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>File Shuttle</string>
    <key>CFBundleDisplayName</key><string>File Shuttle</string>
    <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleIconFile</key><string>AppIcon.icns</string>
    <key>CFBundleExecutable</key><string>file-shuttle</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleDevelopmentRegion</key><string>vi</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
    <key>NSLocalNetworkUsageDescription</key>
    <string>File Shuttle dùng mạng cục bộ để ghép đôi và truyền tệp với thiết bị Android qua Wi-Fi.</string>
    <key>NSBonjourServices</key>
    <array>
        <string>_adb-tls-pairing._tcp</string>
        <string>_adb-tls-connect._tcp</string>
    </array>
</dict>
</plist>
EOF

plutil -lint "$contents/Info.plist" "$contents/Resources/"*.lproj/InfoPlist.strings
# Strip Finder metadata only from the freshly generated bundle.
xattr -cr "$bundle"
codesign --force --sign - "$bundle"
codesign --verify --strict --deep "$bundle"
mv "$bundle" "$stage/$APP"

# Replace only our own build, after the new bundle passes verification.
if [[ -e "$APP" || -L "$APP" ]]; then
    if [[ -L "$APP" || "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist")" != "$BUNDLE_ID" ]]; then
        echo "Không thể thay thế ứng dụng khác tại $APP" >&2
        exit 1
    fi
    mv "$APP" "$stage/previous.app"
fi
mv "$stage/$APP" "$APP"
echo "Đã đóng gói $APP ($VERSION)"
