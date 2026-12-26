# Features from plugins, and add-ons

Obsidian's own community plugins do not run in Ape.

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

## Add-ons

An add-on is a folder `.ape/addons/<id>/` with `addon.json` and `addon.wasm`. It can add
commands and draw code blocks, and gets only the permissions (`read`, `write`) that were allowed
when it was turned on. `addons/sdk` is for writing them in Rust, and `addons/overview` is an
example:

```sh
rustup target add wasm32-unknown-unknown
cd addons/overview && cargo build --release --target wasm32-unknown-unknown
```

## Taking over code

Every plugin belongs to its author. Code may be taken over from MIT, ISC, BSD and Apache plugins if
their notice is kept. GPL and AGPL code would put this whole app under that licence once it is
distributed. Without a licence, nothing may be copied.
