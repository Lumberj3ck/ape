# Vellum

A native notes app that works on Obsidian vaults: plain Markdown files in a folder, with
`.obsidian` settings where they make sense. "Vellum" is a working name.

- **`vellum`** is the app: Rust, no web engine, one file.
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

## What it does

Editor with live preview, reading view, tables, callouts, embeds, section folding, find and
replace, properties as a form, tags, backlinks, outline, bookmarks, quick switcher, search with
Obsidian's operators, graph, canvas, Bases (table, cards, list, board), daily
notes, templates, split view, saved workspaces, earlier versions, PDF export, changeable keys.

`Ctrl+P` lists every command. The window has no frame from the desktop: drag it by the strip along
the top, and resize it at its edges.

## Features that came from plugins

Written from scratch after what the plugins do, without their code. They read the same text in
notes, so existing notes keep working.

| Here | In place of | What is missing |
|--|--|--|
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
| Recent notes first in the quick switcher | Recent Files | a list of its own |

A query with something that is missing says so instead of showing a wrong answer. Not started:
Excalidraw drawings, Templater scripts, encrypted or phone sync, AI plugins.

**Licences.** Every plugin belongs to its author. Code may be taken over from MIT, ISC, BSD and
Apache plugins if their notice is kept. GPL and AGPL code would put this whole app under that
licence once it is distributed. Without a licence, nothing may be copied.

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
| Key press in a note of 10 KB / 100 KB / 1 MB | 2 ms / 13 ms / 190 ms |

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
| `~/.local/share/vellum/secrets` | secrets saved by plugins, readable only by you, not encrypted |

## Not there

- Obsidian Sync and Publish, which are private services.
- In the native app: pictures from the web (shown as links, since loading them tells the site),
  Obsidian themes, Mermaid diagrams, fully typeset formulas (shown as plain characters). The
  plugin window has the last three.
- Vim mode, several windows, slides, audio recording, a map view for Bases,
  building Bases filters from a menu (edit them as text with `Ctrl+E`).
- Fast typing in notes near 1 MB.
- Only Linux has been tried.

## Tests

```sh
cargo test --workspace --no-fail-fast
cd plugin-host && npm test                       # needs `google-chrome`
node test/compat.js <folder of plugins>          # see the top of the file
target/release/vellum-plugins --check --offline <vault>
```
