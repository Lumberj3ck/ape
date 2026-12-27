#!/bin/bash
# Builds the Android app: ./build.sh [--debug] [--install] [ABI…]
#
# ABIs are arm64-v8a (phones, the default) and x86_64 (emulators). Needs the Android SDK with an
# NDK, a platform and build tools, a JDK, and the Rust targets. For signing with a key of your own,
# set APE_KEYSTORE, APE_KEYSTORE_PASSWORD (a file) and APE_KEY_ALIAS. Without them, the
# debug key of the SDK is used, which is fine for one's own phone, but not for publishing.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
sdk=${ANDROID_HOME:-$HOME/Android/Sdk}
if [ -z "${JAVA_HOME:-}" ] && [ -d "$HOME/Android/jdk" ]; then JAVA_HOME=$HOME/Android/jdk; fi
[ -n "${JAVA_HOME:-}" ] && PATH=$JAVA_HOME/bin:$PATH && export JAVA_HOME
last() { ls -d "$1"/* | sort -V | tail -1; }
tools=$(last "$sdk/build-tools")
platform=$(last "$sdk/platforms")/android.jar
ndk=${ANDROID_NDK_HOME:-$(last "$sdk/ndk")}
bin=$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin
min=30
profile=release install= abis=()
for arg in "$@"; do
    case $arg in
        --debug) profile=dev ;;
        --install) install=1 ;;
        *) abis+=("$arg") ;;
    esac
done
[ ${#abis[@]} -gt 0 ] || abis=(arm64-v8a)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
IFS=. read -r major minor patch <<<"$version"
code=$((major * 10000 + minor * 100 + patch + 1))

out=$root/target/android
rm -rf "$out/stage" && mkdir -p "$out/stage/classes" "$out/stage/dex"
for abi in "${abis[@]}"; do
    case $abi in
        arm64-v8a) target=aarch64-linux-android ;;
        x86_64) target=x86_64-linux-android ;;
        *) echo "Unknown ABI $abi" >&2 && exit 1 ;;
    esac
    name=${target//-/_}
    export "CC_$name=$bin/$target$min-clang" "CXX_$name=$bin/$target$min-clang++" "AR_$name=$bin/llvm-ar" "CARGO_TARGET_${name^^}_LINKER=$bin/$target$min-clang"
    export ANDROID_NDK_ROOT=$ndk
    # Pages of 16 KB, which newer phones have, and without the folders of whoever builds it.
    export "CARGO_TARGET_${name^^}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384 --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}/registry/src= --remap-path-prefix=$root=ape"
    (cd "$root" && cargo build -p ape-android --lib --target "$target" --profile "$profile")
    mkdir -p "$out/stage/lib/$abi"
    "$bin/llvm-strip" -o "$out/stage/lib/$abi/libape.so" "$root/target/$target/$([ $profile = dev ] && echo debug || echo release)/libape.so"
done

cd "$out/stage"
"$tools/aapt2" compile --dir "$here/res" -o res.zip
"$tools/aapt2" link -I "$platform" --manifest "$here/AndroidManifest.xml" --min-sdk-version $min --target-sdk-version 35 --version-code "$code" --version-name "$version" -o app.apk res.zip
javac -Xlint:-options -source 17 -target 17 -classpath "$platform" -d classes "$here"/java/io/github/lumberj3ck/ape/*.java
python3 "$root/packaging/android-calls.py" "$(dirname "$platform")" $min classes
"$tools/d8" --release --min-api $min --lib "$platform" --output dex $(find classes -name '*.class')
zip -q -j app.apk dex/classes.dex
# Uncompressed, so that Android can use it in place.
zip -q -0 -r app.apk lib
mkdir assets
python3 "$root/packaging/notices.py" ape-android "$target" assets/THIRD-PARTY.txt
cp "$root/LICENSE" assets
zip -q -r app.apk assets
"$tools/zipalign" -f -P 16 4 app.apk aligned.apk
final=$out/ape-$version.apk
if [ -n "${APE_KEYSTORE:-}" ]; then
    "$tools/apksigner" sign --ks "$APE_KEYSTORE" --ks-pass "file:$APE_KEYSTORE_PASSWORD" --ks-key-alias "$APE_KEY_ALIAS" --out "$final" aligned.apk
else
    debug=$HOME/.android/debug.keystore
    [ -f "$debug" ] || keytool -genkeypair -keystore "$debug" -storepass android -keypass android -alias androiddebugkey -dname "CN=Android Debug,O=Android,C=US" -keyalg RSA -keysize 2048 -validity 10000
    "$tools/apksigner" sign --ks "$debug" --ks-pass pass:android --out "$final" aligned.apk
fi
ls -lh "$final"
[ -z "$install" ] || "$sdk/platform-tools/adb" ${ADB_SERIAL:+-s "$ADB_SERIAL"} install -r "$final"
