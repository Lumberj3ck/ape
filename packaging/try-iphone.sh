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
xcrun simctl install "$phone" "$app"
# What it says when it cannot start is only seen this way. The first start is slow on a new phone,
# which would be too long for the test, so that one uses the app that runs already.
xcrun simctl launch --console-pty "$phone" $id > "$out/console.txt" 2>&1 &
sleep 3
sample Ape 5 -file "$out/start.txt" >/dev/null 2>&1 || true
sleep 40
cat "$out/console.txt"
xcrun simctl io "$phone" screenshot "$out/0-first.png"
(cd "$work" && xcodegen --quiet)
status=0
xcodebuild test -project "$work/ApeTest.xcodeproj" -scheme ApeTest -destination "id=$phone" \
    -resultBundlePath "$work/result.xcresult" > "$out/test.log" 2>&1 || status=$?
grep -E "error:|Test Case|\*\* " "$out/test.log" || true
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
grep -rqx "Second line" "$home/Documents" || { echo "What was typed is not in a note" >&2; exit 1; }
