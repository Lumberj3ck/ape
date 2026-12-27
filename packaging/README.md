# Making a release

1. Set the version in `Cargo.toml` (`[workspace.package]`), run `cargo check` for `Cargo.lock`, and
   write a section for it in `CHANGELOG.md`.
2. Commit, push, and push a tag `v<version>`. GitHub then runs the tests, builds the files for Linux
   and makes a draft of the release.
3. Build the Android app with the release key, which is not on GitHub:

   ```sh
   APE_KEYSTORE=… APE_KEYSTORE_PASSWORD=… APE_KEY_ALIAS=ape crates/ape-android/build.sh
   ```

   Every version must be signed with the same key, or phones refuse the update.
4. Add the `.apk` and `SHA256SUMS` to the draft with `gh release upload`, and publish it.

| | |
|--|--|
| `linux.sh` | builds the `.tar.gz` and the `.deb` |
| `notices.py` | collects the licences of everything that is built in |
