# Making a release

1. Set the version in `Cargo.toml` (`[workspace.package]`), run `cargo check` for `Cargo.lock`, and
   write a section for it in `CHANGELOG.md`.
2. Commit, push, and push a tag `v<version>`. GitHub then runs the tests, builds the files for Linux,
   builds the iPhone app, tries both phone apps on virtual phones, and makes a draft of the release.
3. Build the Android app with the release key, which is not on GitHub:

   ```sh
   APE_KEYSTORE=… APE_KEYSTORE_PASSWORD=… APE_KEY_ALIAS=ape crates/ape-android/build.sh
   ```

   Every version must be signed with the same key, or phones refuse the update.
4. Add the `.apk`, as `ape-<version>-android-arm64.apk`, and `SHA256SUMS` to the draft with `gh release upload`, and publish it.

| | |
|--|--|
| `linux.sh` | builds the `.tar.gz` and the `.deb` |
| `try-android.sh` | starts an app on a virtual phone and takes pictures of it |
| `try-iphone.sh` | the same for the iPhone app, on a Mac |
| `notes.py` | the text of a release, from `CHANGELOG.md` |
| `notices.py` | collects the licences of everything that is built in |
| `android-calls.py` | finds calls that the oldest supported Android does not have; part of the build |
