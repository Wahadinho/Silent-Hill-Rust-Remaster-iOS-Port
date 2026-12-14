#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT_DIR"

PKG_DIR="target/ios-final-package"
APP_NAME="Silent Hill: RR"
APP_DIR="$PKG_DIR/Payload/$APP_NAME.app"
OUT_IPA="Silent_Hill_RR_Lite.ipa"
SRC_ICON="$ROOT_DIR/icon.png"

echo "[1/4] Pripremam bundle strukturu i ikonice..."
rm -rf "$PKG_DIR"
mkdir -p "$APP_DIR"

if [ -f "$SRC_ICON" ]; then
    sips -z 120 120 "$SRC_ICON" --out "$APP_DIR/AppIcon60x60@2x.png" >/dev/null
    sips -z 180 180 "$SRC_ICON" --out "$APP_DIR/AppIcon60x60@3x.png" >/dev/null
    sips -z 152 152 "$SRC_ICON" --out "$APP_DIR/AppIcon76x76@2x~ipad.png" >/dev/null
    sips -z 167 167 "$SRC_ICON" --out "$APP_DIR/AppIcon83.5x83.5@2x~ipad.png" >/dev/null
    sips -z 1024 1024 "$SRC_ICON" --out "$APP_DIR/AppIcon1024x1024.png" >/dev/null
fi

echo "[2/4] Generisem Info.plist (Game Mode, Fullscreen, Landscape)..."
BUNDLE_ID="$(python3 -c 'print("www."+"vrkutak."+"com.sh1")')"
cat << PLIST > "$APP_DIR/Info.plist"
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.https://apple.com">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>$APP_NAME</string>
    <key>CFBundleExecutable</key>
    <string>silent-hill-remaster</string>
    <key>CFBundleIdentifier</key>
    <string>$BUNDLE_ID</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>$APP_NAME</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>1.5.0</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.games</string>
    <key>GCSupportsGameMode</key>
    <true/>
    <key>LSSupportsGameMode</key>
    <true/>
    <key>GCSupportsControllerUserInteraction</key>
    <true/>
    <key>LSRequiresIPhoneOS</key>
    <true/>
    <key>MinimumOSVersion</key>
    <string>16.0</string>
    <key>UILaunchScreen</key>
    <dict/>
    <key>UIRequiresFullScreen</key>
    <true/>
    <key>UIViewControllerBasedStatusBarAppearance</key>
    <false/>
    <key>UIStatusBarHidden</key>
    <true/>
    <key>CADisableMinimumFrameDurationOnPhone</key>
    <true/>
    <key>UIDeviceFamily</key>
    <array>
        <integer>1</integer>
        <integer>2</integer>
    </array>
    <key>CFBundleIcons</key>
    <dict>
        <key>CFBundlePrimaryIcon</key>
        <dict>
            <key>CFBundleIconFiles</key>
            <array>
                <string>AppIcon60x60</string>
            </array>
        </dict>
    </dict>
    <key>CFBundleIcons~ipad</key>
    <dict>
        <key>CFBundlePrimaryIcon</key>
        <dict>
            <key>CFBundleIconFiles</key>
            <array>
                <string>AppIcon60x60</string>
                <string>AppIcon76x76</string>
                <string>AppIcon83.5x83.5</string>
            </array>
        </dict>
    </dict>
    <key>UISupportedInterfaceOrientations</key>
    <array>
        <string>UIInterfaceOrientationLandscapeLeft</string>
        <string>UIInterfaceOrientationLandscapeRight</string>
    </array>
    <key>UISupportedInterfaceOrientations~ipad</key>
    <array>
        <string>UIInterfaceOrientationLandscapeLeft</string>
        <string>UIInterfaceOrientationLandscapeRight</string>
    </array>
    <key>UIFileSharingEnabled</key>
    <true/>
    <key>LSSupportsOpeningDocumentsInPlace</key>
    <true/>
</dict>
</plist>
PLIST

plutil -lint "$APP_DIR/Info.plist"

echo "[3/4] Kompajliram release binarni fajl za iOS (aarch64-apple-ios)..."
IPHONEOS_DEPLOYMENT_TARGET=16.0 RUSTFLAGS="-C link-arg=-target -C link-arg=arm64-apple-ios16.0" cargo build --release --target aarch64-apple-ios -p app
cp target/aarch64-apple-ios/release/silent-hill-remaster "$APP_DIR/silent-hill-remaster"

echo "[4/4] Pakujem $OUT_IPA..."
rm -f "$OUT_IPA"
(cd "$PKG_DIR" && zip -qr "../../$OUT_IPA" Payload)
ls -lh "$OUT_IPA"
