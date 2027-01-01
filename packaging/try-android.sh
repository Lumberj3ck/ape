#!/bin/bash
# Starts the app on a new virtual phone: try-android.sh API APK FOLDER_FOR_PICTURES
# Needs the Android SDK and KVM. Fails if the app ends or Android says that it does not answer.
set -euo pipefail
api=$1 apk=$2 out=$3
app=io.github.lumberj3ck.ape
sdk=${ANDROID_HOME:-$HOME/Android/Sdk}
image="system-images;android-$api;default;x86_64"
tools=$sdk/cmdline-tools/latest/bin
mkdir -p "$out"
(yes || true) | "$tools/sdkmanager" --install emulator platform-tools "$image" >/dev/null
export ANDROID_AVD_HOME=${ANDROID_AVD_HOME:-$HOME/.android/avd}
mkdir -p "$ANDROID_AVD_HOME"
echo no | "$tools/avdmanager" create avd --force --name ape-test --package "$image" >/dev/null
adb() { timeout 120 "$sdk/platform-tools/adb" "$@"; }
"$sdk/emulator/emulator" -avd ape-test -no-window -no-audio -no-boot-anim -no-snapshot \
    -gpu swiftshader_indirect -memory 3072 -cores 4 -skin 540x1200 > "$out/emulator.log" 2>&1 &
trap 'kill %1 2>/dev/null || true' EXIT
started() {
    timeout 300 bash -c "until [ \"\$('$sdk/platform-tools/adb' shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')\" = 1 ]; do sleep 2; done"
    sleep 5
}
started
adb install "$apk"
adb logcat -c
adb shell am start -W -n "$app/.Main"
picture() { sleep "$2"; adb exec-out screencap -p > "$out/$1.png"; }
picture start 8
# “Create a vault”
adb shell input tap 85 449
picture vault 5
adb shell input keyevent KEYCODE_HOME
sleep 2
# Text that another app shares becomes a line in today's note.
adb shell "am start -W -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT 'Shared line' -n $app/.Main"
picture shared 6
# The field, and some keys of the keyboard.
adb shell input tap 200 370
picture keyboard 5
for x in 120 270 420; do adb shell input tap $x 960; sleep 0.3; done
picture typed 3
adb logcat -d > "$out/log.txt"
# From now on, Android closes every app that is left, but keeps its process, as it does when it
# needs memory or when an app is swiped away. The app has to save in time, and to start again.
adb shell settings put global always_finish_activities 1
adb reboot
sleep 10
adb wait-for-device
started
# The connection can still break right after a start.
for _ in 1 2 3 4 5; do adb root && break; sleep 3; adb wait-for-device; done
sleep 3
adb wait-for-device
adb shell am start -W -a android.intent.action.VIEW -d ape://new -n "$app/.Main"
picture new 6
# A new note starts in its name, and Enter goes on to the text.
adb shell "input text garden; sleep 1; input keyevent KEYCODE_ENTER"
picture named 2
# The letters go through the keyboard and the home button does not, so it could overtake them.
adb shell "input text zebra; sleep 0.3; input keyevent KEYCODE_HOME"
picture left 2
adb shell "grep -r . /data/data/$app/files/vaults" | tee "$out/notes.txt"
adb logcat -d >> "$out/log.txt"
grep -qi "/garden.md:zebra" "$out/notes.txt"
adb shell am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n "$app/.Main" | tee "$out/again.txt"
picture again 3
grep -q "Status: ok" "$out/again.txt"
adb logcat -d >> "$out/log.txt"
grep -E "FATAL EXCEPTION|Fatal signal|ANR in $app|panicked" "$out/log.txt" && exit 1
adb shell pidof "$app"
