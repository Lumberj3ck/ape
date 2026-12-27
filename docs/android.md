# Android

Files on the left, properties and backlinks on the right: swipe, or use the buttons. Below are the
search, today's note, a new note, all commands and the open notes. Menus come up from below and go
away when they are pulled down. Above the keyboard are undo, links, checkboxes, indenting and
formatting. Hold a word to select it, and a file for its menu. Sharing text or a picture with Ape
adds it to today's note, and holding the app's icon offers a new note or a line for today.

Vaults are in the app's own storage, which Android deletes together with the app, so set up sync.
A folder that belongs to another app, such as an Obsidian vault in Documents, can be opened too;
Android asks for access to all files then.

Not on phones: Git, PDF export, two notes side by side. There is no sync while
the app is closed.

## Install

Get the `.apk` from the [latest release](https://github.com/Lumberj3ck/ape/releases/latest) with the
phone and open it. Android asks whether the browser may install apps. There is no update by itself:
install the next version over this one, and the vaults stay.

A version you built yourself is signed with another key and has to be removed first, together with
the vaults in it, so sync before.

## Build it

```sh
rustup target add aarch64-linux-android
crates/ape-android/build.sh              # target/android/ape-<version>.apk
crates/ape-android/build.sh --install    # and onto a phone connected with adb
```

Needs the Android SDK (`~/Android/Sdk` or `ANDROID_HOME`) with build tools, a platform and an NDK,
and a JDK. No Gradle. The file is signed with the debug key of the SDK unless `APE_KEYSTORE` is
set, see the top of the script; updates only install over a version signed with the same key. The
app runs on Android 11 and newer.
