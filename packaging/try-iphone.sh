#!/bin/bash
# Uses the app on a new virtual iPhone: try-iphone.sh APP FOLDER_FOR_PICTURES
# Needs a Mac with Xcode and XcodeGen. Fails if the app ends, or if what was typed is not in a note.
set -euo pipefail
app=$1 out=$2
id=io.github.lumberj3ck.ape
root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$out"
work=$(mktemp -d)
cp "$root"/crates/ape-ios/test/*.* "$work"
xcrun swiftc "$root/crates/ape-ios/app/Change.swift" "$root/crates/ape-ios/test/change/main.swift" -o "$work/change"
"$work/change"
phone=$(xcrun simctl create ape-test "iPhone 17")
trap 'xcrun simctl delete "$phone" || true' EXIT
xcrun simctl bootstatus "$phone" -b
(cd "$work" && xcodegen --quiet)
test=(-project "$work/ApeTest.xcodeproj" -scheme ApeTest -destination "id=$phone" -derivedDataPath "$work/built")
xcodebuild build-for-testing "${test[@]}" > "$out/build.log" 2>&1 || { tail -30 "$out/build.log"; exit 1; }
for try in 1 2 3; do
    xcrun simctl uninstall "$phone" $id || true
    xcrun simctl install "$phone" "$app"
    # What it says when it cannot start is only seen this way. The first start is slow on a new
    # phone, which would be too long for the test, so that one uses the app that runs already.
    SIMCTL_CHILD_APE_TRACE=1 xcrun simctl launch --console-pty "$phone" $id > "$out/console.txt" 2>&1 &
    sleep 30
    cat "$out/console.txt"
    xcrun simctl io "$phone" screenshot "$out/0-first.png"
    status=0
    rm -rf "$work/result.xcresult"
    xcodebuild test-without-building "${test[@]}" -resultBundlePath "$work/result.xcresult" > "$out/test.log" 2>&1 || status=$?
    grep -E "error:|Test Case|\*\* " "$out/test.log" || true
    # Virtual phones on slow computers can take minutes for this, whatever the app does.
    grep -qE "Timed out attempting to launch app|Timed out waiting for confirmation of orientation change|has not loaded accessibility|the keyboard was too slow" "$out/test.log" || break
    echo "The phone was too slow, again"
done
xcrun xcresulttool export attachments --path "$work/result.xcresult" --output-path "$work/pictures"
# They are called after numbers, and their names are in a list.
python3 - "$work/pictures" "$out" <<'PY'
import json, pathlib, shutil, sys
source, out = map(pathlib.Path, sys.argv[1:])
for test in json.loads((source / "manifest.json").read_text()):
    for a in test["attachments"]:
        name = a["suggestedHumanReadableName"].split("_")[0]
        if name[:1].isdigit():
            shutil.copy(source / a["exportedFileName"], out / f"{name}.png")
PY
xcrun simctl spawn "$phone" log show --last 10m --style compact --predicate 'process == "Ape"' > "$out/log.txt" 2>/dev/null || true
cp ~/Library/Logs/DiagnosticReports/Ape* "$out" 2>/dev/null || true
home=$(xcrun simctl get_app_container "$phone" $id data)
(cd "$home" && find Documents "Library/Application Support" -type f) | tee "$out/files.txt"
[ $status = 0 ]
# It starts again with the same note, and becomes dark together with the phone.
xcrun simctl terminate "$phone" $id || true
SIMCTL_CHILD_APE_TRACE=1 xcrun simctl launch --console-pty "$phone" $id > "$out/console-again.txt" 2>&1 &
sleep 20
xcrun simctl io "$phone" screenshot "$out/10-again.png"
xcrun simctl ui "$phone" appearance dark
sleep 10
xcrun simctl io "$phone" screenshot "$out/11-dark.png"
tail -5 "$out/console-again.txt"
grep -q "> Dark(true)" "$out/console-again.txt" || { echo "It did not notice that the phone became dark" >&2; exit 1; }
[ -n "$(find "$home/Documents" -iname garden.md)" ] || { echo "The new note did not get its name" >&2; exit 1; }
# The keyboard can correct the last one.
for line in "Second line" "[Tt]hird"; do
    grep -rqx "$line" "$home/Documents" || { echo "This is not in a note: $line" >&2; exit 1; }
done
