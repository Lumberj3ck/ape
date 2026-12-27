# iPhone

The same app as on [Android](android.md), with the same screens and gestures. It is new: every
version is used on a virtual iPhone before it is published, but so far on no real one.

Vaults are in the app's own folder, which the Files app shows as “Ape” below “On My iPhone”. iOS
deletes it together with the app, so set up [sync](sync.md). A folder that belongs to another app,
such as a vault of Obsidian, can be opened too: choose it in the picker that comes up.

Not on iPhones: Git, PDF export, two notes side by side, and a place in the menu for sharing. There
is no sync while the app is closed.

## Install

Apple only lets apps onto an iPhone that are signed, and signing for everybody needs a paid
membership, so Ape is not in the App Store. The `.ipa` of a release is not signed. A tool such as
[AltStore](https://altstore.io) or [Sideloadly](https://sideloadly.io) signs it with your own Apple
ID and installs it. With a free account, that has to be renewed every 7 days, which these tools can
do by themselves. Both need a computer with Windows or macOS. iOS then wants Developer Mode, in
Settings below Privacy & Security, and that you trust your Apple ID, in General below VPN & Device
Management. The vaults stay when it is renewed or updated, but not when the app is deleted.

It runs on iOS 16 and newer.

## Build it

On a Mac with Xcode 26:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
crates/ape-ios/build.sh                # target/ios/ape-<version>-ios-unsigned.ipa
crates/ape-ios/build.sh --simulator    # target/ios-simulator/Payload/Ape.app
packaging/try-iphone.sh target/ios-simulator/Payload/Ape.app pictures
```

There is no Xcode project. What iOS needs around the app is in `crates/ape-ios/app`: the keyboard,
fingers, links and the picker for folders. The last line types into a note on a new virtual iPhone,
and needs [XcodeGen](https://github.com/yonaskolb/XcodeGen).
