# Vellum

A native notes app that works on Obsidian vaults: plain Markdown files in a folder, with
`.obsidian` settings where they make sense. "Vellum" is a working name.

- **`vellum`** is the app: Rust, no web engine, one file.
- **The Android app** is the same program with a layout for phones.
- **Sync** between devices goes through a bucket of your own, encrypted end to end.
- The best community plugins are being rebuilt as **features of the app**, see below.
- **Add-ons** are Vellum's own plugins: small sandboxed WebAssembly programs inside the native app.
- **`vellum-plugins`** runs Obsidian's community plugins themselves, in a window of its own. It is
  meant to go away; for now PDF export needs it, and it only starts when it is used.

It was made from public material: the published `obsidian.d.ts` API, the JSON Canvas
specification, Obsidian's help pages, and the code of plugins. Obsidian's own code was not used.
Its terms do have a clause about developing competing products, so get legal advice before
publishing or selling this.

## Build and run

Needs Rust 1.92, Node.js, and for plugins `libwebkit2gtk-4.1-0` on Linux.

```sh
cd plugin-host && npm ci --ignore-scripts && node build.js && cd ..
cargo build --release
target/release/vellum ~/Notes
```

`vellum-plugins` contains the built files of `plugin-host`. After changing those, run
`node build.js` and `touch crates/vellum-plugins/src/main.rs` before `cargo build`. Keep both
programs in the same folder, or in `PATH`.

Without a folder, `vellum` opens the vault used last. `--startup-time` prints the time to the
first frame and exits.

### Android

```sh
rustup target add aarch64-linux-android
crates/vellum-android/build.sh              # target/android/vellum-<version>.apk
crates/vellum-android/build.sh --install    # and onto a phone connected with adb
```

Needs the Android SDK (`~/Android/Sdk` or `ANDROID_HOME`) with build tools, a platform and an NDK,
and a JDK. No Gradle. The file is signed with the debug key of the SDK unless `VELLUM_KEYSTORE` is
set, see the top of the script; updates only install over a version signed with the same key. The
app runs on Android 11 and newer.

## What it does

Editor with live preview, reading view, tables, callouts, embeds, section folding, find and
replace, properties as a form, tags, backlinks, outline, bookmarks, quick switcher, search with
Obsidian's operators, graph, canvas, Bases (table, cards, list, board), daily
notes, templates, split view, saved workspaces, earlier versions, PDF export, changeable keys,
Vim mode.

Besides Markdown, notes can have typeset formulas (`$…$`, `$$…$$`), Mermaid diagrams, footnotes,
`query` blocks, task boxes in other states (`[/]`, `[-]`, `[>]`, `[!]`, `[?]`), and the common HTML
tags, such as `<details>`, `<kbd>`, `<sub>` and `<u>`. Pictures from the web are loaded, which tells
the sites that you look at them; Settings, Editor turns that off.

Selected text has buttons above it for bold, links and so on, and the mark next to a heading changes
its level. A picture goes to a side with `![[a.png#left|300]]`, `#right` or `#center`, or with the
same words as in `![[a.png|right|300]]`, and the text after it goes next to it.

There are 29 themes in Settings, Appearance, or with the command “Choose theme”: one is used while the
window is light and one while it is dark. The look, and all themes but Vellum Light and Vellum Dark,
are after [MarkText](https://github.com/marktext/marktext).

`Ctrl+P` lists every command. The window has no frame from the desktop: drag it by the strip along
the top, and resize it at its edges.

## Settings of the vault

These are read from `.obsidian` when a vault is opened and when the window is used again, and are
never written there. What is chosen in Vellum's own settings goes first.

| | |
|--|--|
| Editor | Vim keys, line numbers, live preview or source, reading view first, readable line length, strict line breaks, tabs or spaces |
| Files and links | shortest, relative or whole paths, `[[ ]]` or Markdown links, where new notes go, excluded files, deleted files to `.trash` or the system's trash |
| Others | accent colour, hotkeys of commands that exist here, types of properties |

Not read: themes and CSS snippets (Vellum has its own themes), fonts, and deleting files for good (they go to the system's trash).

`vellum 'obsidian://open?vault=Notes&file=Plan'` follows such an address, also with `new`, `search`
and `daily`. The vault has to be one that was opened before.

## Vim mode

Turned on in Settings, Editor, or by the vault. It has motions with counts, operators, text objects,
visual mode by characters, lines and blocks, registers, marks, macros, `.`, search, `:s` and other
commands. `:w`, `:q`, `:e` and `:sp` work on notes, and `gd` or `gf` follows a link.

The file `.obsidian.vimrc` in the vault is read as in the plugin Vimrc Support: `map` and its kin,
`let mapleader`, `set`, and `exmap name obcommand …` for the commands of the app.

## Sync between devices

Settings, Sync. It works with Cloudflare R2, Amazon S3, Backblaze B2 and other S3-compatible
buckets, and takes the place of the plugins Remotely Save and Self-hosted LiveSync. A new bucket gets
the format of Remotely Save with its encryption method "rclone crypt", so `rclone` can read it
without this app. Existing buckets of both plugins can be used, also together with Obsidian.

For a bucket of LiveSync, the password is its end-to-end encryption passphrase, and the folder is its
bucket prefix, which is mostly empty. Its settings are read from the bucket, so sync once in Obsidian
first. Not supported: LiveSync with CouchDB or directly between devices, a key of its own for names
("ID derivation"), and its sync of hidden files and settings.

For R2: create a bucket, then an API token with "Object Read & Write" for this bucket only. Enter
the S3 API address, the bucket, both keys, and a password of your own. "Set up another device" then
shows a code for the camera of the phone, with everything but the password.

- Contents and names of notes are encrypted on the device. The provider sees how many files there
  are, how large they are, when they changed, and the name of the folder in the bucket. Without the
  password nobody can get the notes back, you included.
- It syncs on start, five seconds after changes, every five minutes, and when the phone app is left
  or opened.
- If a note changed on two devices, both changes are merged. Where they touch the same lines, both
  versions are kept, the second one as "name (other version)". A change wins over a deletion.
- What was deleted elsewhere goes to `.trash` in the vault. If more than half of the files would be
  deleted, it asks first.
- Hidden files stay on the device, except the settings for daily notes, templates, bookmarks and
  property types. Files over 200 MB are left out.

## Android

Files on the left, properties and backlinks on the right: swipe, or use the buttons. Below are the
search, today's note, a new note, all commands and the open notes. Menus come up from below and go
away when they are pulled down. Above the keyboard are undo, links, checkboxes, indenting and
formatting. Hold a word to select it, and a file for its menu. Sharing text or a picture with Vellum
adds it to today's note, and holding the app's icon offers a new note or a line for today.

Vaults are in the app's own storage, which Android deletes together with the app, so set up sync.
A folder that belongs to another app, such as an Obsidian vault in Documents, can be opened too;
Android asks for access to all files then.

Not on phones: Git, community plugins, PDF export, two notes side by side. There is no sync while
the app is closed.

## Features that came from plugins

Written from scratch after what the plugins do, without their code. They read the same text in
notes, so existing notes keep working.

| Here | In place of | What is missing |
|--|--|--|
| Encrypted sync with a bucket | Remotely Save | Dropbox, OneDrive, WebDAV; choosing files |
| The same, with its buckets | Self-hosted LiveSync | CouchDB, peer to peer, hidden files and settings |
| Sync with Git, by hand or every few minutes | Git | branches, history and choosing single files |
| `tasks` blocks, repeating tasks, done dates | Tasks | `by function`, regex, urgency, the edit window |
| `dataview` blocks: TABLE, LIST, TASK | Dataview | `dataviewjs`, inline queries, FLATTEN, CALENDAR |
| Calendar in the sidebar, with tasks that are due | Calendar | weekly notes |
| Tables with Tab and Enter, columns, sorting | Advanced Tables | formulas |
| Board view of a base | Kanban | the format of that plugin's own files |
| Moving list items with what is below them | Outliner | zooming and dragging |
| Adding a line to today's note (`Ctrl+Shift+N`) | QuickAdd | other targets, macros |
| Renaming a tag everywhere (right click on it) | Tag Wrangler | |
| Tidying up a note | Linter | everything but empty lines and spaces |
| Vim mode with `.obsidian.vimrc` | Vimrc Support | `jsfile`, `jscommand` |
| Recent notes first in the quick switcher | Recent Files | a list of its own |

A query with something that is missing says so instead of showing a wrong answer. Not started:
Excalidraw drawings, Templater scripts, AI plugins.

**Licences.** Every plugin belongs to its author. Code may be taken over from MIT, ISC, BSD and
Apache plugins if their notice is kept. GPL and AGPL code would put this whole app under that
licence once it is distributed. Without a licence, nothing may be copied.

The colours of the themes are from MarkText (MIT), and notes are in Open Sans (Apache 2.0). Both
licences are in `crates/vellum-app/fonts`.

## Community plugins

`Ctrl+Shift+P` opens the plugin window; its settings install and update plugins. They see a copy
of Obsidian's interface and work on the same files as the native app.

Plugins can only reach the vault and the web. The setting "full access" lets them run programs
and use other files too. It is off by default and set for each vault; turn it on only for
plugins you trust.

The 400 most downloaded plugins were tried, out of about 12,000. Three have no program in their
latest release. Of the other 393, without full access:

| | Start | Start, and all views and commands tried gave no error |
|--|--:|--:|
| Sandboxed Chrome, no network | 388 | 330 |
| The plugin window itself, no network | 387 | not tried |

"No error" does not prove that a plugin does everything right, and some errors only come from the
missing network or an empty vault. Known not to start: Memos and Telegram Sync (need full access),
Tray and File Link (use parts of Electron that do not exist here), Remotely Secure (waits for its
terms to be accepted), and ZotLit in the plugin window (uses syntax WebKitGTK cannot read).

## Add-ons

An add-on is a folder `.vellum/addons/<id>/` with `addon.json` and `addon.wasm`. It can add
commands and draw code blocks, and gets only the permissions (`read`, `write`) that were allowed
when it was turned on. `addons/sdk` is for writing them in Rust, and `addons/overview` is an
example:

```sh
rustup target add wasm32-unknown-unknown
cd addons/overview && cargo build --release --target wasm32-unknown-unknown
```

## Speed

Intel i5-9300H, a made-up vault of 10,000 notes (40 MB), release build. The window figures are
from a virtual display without a graphics card, and other programs were running.

| | |
|--|--:|
| Start to first frame | 78–138 ms, usually about 119 ms |
| Memory, 10,000 notes | 185 MB |
| First scan of the vault, once | about 260 ms |
| Load the saved index / check for changes | 50 ms / 45 ms |
| Quick switcher, each key | 3 ms |
| Search in all text | 32–48 ms |
| Key press in a note of 10 KB / 100 KB / 1 MB | 2 ms / 16 ms / 185 ms |

Obsidian was not measured, so these are not a comparison.

```sh
cargo run --release -p vellum-core --example bench -- /tmp/bench-vault
cargo test --release -p vellum large_note -- --ignored --nocapture
```

## What it keeps outside the vault

| | |
|--|--|
| `~/.config/vellum` | settings, last vault, open and recent notes |
| `~/.cache/vellum` | index, which can be deleted |
| `~/.local/share/vellum/versions` | earlier versions of notes, for 14 days |
| `~/.config/vellum/buckets.json` | how vaults are synced, with keys and password, readable only by you, not encrypted |
| `~/.local/share/vellum/sync` | what the last sync saw, with the text of notes, for merging |
| `~/.local/share/vellum/secrets` | secrets saved by plugins, readable only by you, not encrypted |

## Not there

- Obsidian Sync and Publish, which are private services. An app for iPhones.
- Obsidian themes and CSS snippets in the native app. The plugin window has them.
- Several windows, slides, audio recording, a map view for Bases,
  building Bases filters from a menu (edit them as text with `Ctrl+E`).
- Fast typing in notes near 1 MB.
- On computers, only Linux has been tried.

## Tests

```sh
cargo test --workspace --no-fail-fast
cd plugin-host && npm test                       # needs `google-chrome`
node test/compat.js <folder of plugins>          # see the top of the file
target/release/vellum-plugins --check --offline <vault>
```
