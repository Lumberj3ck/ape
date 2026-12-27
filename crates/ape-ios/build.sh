#!/bin/bash
# Builds the iPhone app on a Mac: ./build.sh [--debug] [--simulator]
#
# Needs Xcode and the Rust target. For iPhones, it makes an .ipa that is not signed: whoever
# installs it signs it with an Apple ID of their own. For the simulator, it makes Ape.app.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
min=16.0
profile=release target=aarch64-apple-ios sdk=iphoneos platform=iPhoneOS suffix=
for arg in "$@"; do
    case $arg in
        --debug) profile=dev ;;
        --simulator) target=aarch64-apple-ios-sim sdk=iphonesimulator platform=iPhoneSimulator suffix=-simulator ;;
        *) echo "Unknown option $arg" >&2 && exit 1 ;;
    esac
done
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
IFS=. read -r major minor patch <<<"$version"
code=$((major * 10000 + minor * 100 + patch + 1))

export IPHONEOS_DEPLOYMENT_TARGET=$min
name=${target//-/_}
# Without the folders of whoever builds it.
export "CARGO_TARGET_$(tr '[:lower:]' '[:upper:]' <<<"$name")_RUSTFLAGS=--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}/registry/src= --remap-path-prefix=$root=ape"
(cd "$root" && cargo build -p ape-ios --lib --locked --target "$target" --profile "$profile")

out=$root/target/ios$suffix
app=$out/Payload/Ape.app
rm -rf "$out" && mkdir -p "$app"
frameworks=()
for f in UIKit Metal QuartzCore CoreGraphics CoreText CoreFoundation Foundation Security SystemConfiguration UniformTypeIdentifiers; do frameworks+=(-framework "$f"); done
xcrun --sdk $sdk swiftc -swift-version 5 -O -module-name Ape -target "arm64-apple-ios$min$suffix" \
    -import-objc-header "$here/app/ape.h" "$here"/app/*.swift \
    -L "$root/target/$target/$([ $profile = dev ] && echo debug || echo release)" -lape_ios -lc++ -lobjc "${frameworks[@]}" \
    -Xlinker -dead_strip -o "$app/Ape"
[ $profile = dev ] || xcrun strip -x "$app/Ape"

cp "$here/app/Info.plist" "$app/Info.plist"
xcrun actool "$here/app/Assets.xcassets" --compile "$app" --platform $sdk --minimum-deployment-target $min \
    --app-icon AppIcon --target-device iphone --target-device ipad --output-partial-info-plist "$out/icon.plist" >/dev/null
set_() { /usr/libexec/PlistBuddy -c "$1" "$app/Info.plist"; }
set_ "Merge $out/icon.plist"
set_ "Set :CFBundleShortVersionString $version"
set_ "Set :CFBundleVersion $code"
set_ "Add :CFBundleSupportedPlatforms array"
set_ "Add :CFBundleSupportedPlatforms:0 string $platform"
set_ "Add :DTPlatformName string $sdk"
set_ "Add :DTSDKName string $sdk$(xcrun --sdk $sdk --show-sdk-version)"
plutil -convert binary1 "$app/Info.plist"
python3 "$root/packaging/notices.py" ape-ios "$target" "$app/THIRD-PARTY.txt"
cp "$root/LICENSE" "$app"
if [ -n "$suffix" ]; then
    codesign --force --sign - "$app"
    du -sh "$app"
else
    (cd "$out" && zip -q -r "ape-$version-ios-unsigned.ipa" Payload)
    ls -lh "$out"/*.ipa
fi
