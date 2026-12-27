# Guide

To try things without your own notes, open the vault in [`demo`](demo): `ape docs/demo`.

## Notes

Editor with live preview, reading view, tables, callouts, embeds, section folding, find and
replace, properties as a form, tags, backlinks, outline, bookmarks, quick switcher, search with
Obsidian's operators, graph, canvas, Bases (table, cards, list, board), daily
notes, templates, split view, saved workspaces, earlier versions, PDF export, changeable keys,
Vim mode.

Besides Markdown, notes can have typeset formulas (`$…$`, `$$…$$`), Mermaid diagrams, footnotes,
`query` blocks, task boxes in other states (`[/]`, `[-]`, `[>]`, `[!]`, `[?]`), and the common HTML
tags, such as `<details>`, `<kbd>`, `<sub>` and `<u>`. Pictures from the web are loaded, which tells
the sites that you look at them; Settings, Editor turns that off.

The name of a note is above it as a title, and clicking it renames the note. Notes that start with a
heading that says the same do not get another one. Settings, Editor turns this off, and so does “Show
inline title” in the settings of the vault.

Selected text has buttons above it for bold, links and so on, and the mark next to a heading changes
its level. A picture goes to a side with `![[a.png#left|300]]`, `#right` or `#center`, or with the
same words as in `![[a.png|right|300]]`, and the text after it goes next to it.

There are 29 themes in Settings, Appearance, or with the command “Choose theme”: one is used while the
window is light and one while it is dark. The look, and all themes but Ape Light and Ape Dark,
are after [MarkText](https://github.com/marktext/marktext).

`Ctrl+P` lists every command, and new canvases, bases and the graph are opened from there. The strip on
the left edge has only the views of the sidebar and what is done with files; pressing the view that is
shown hides the sidebar. How far the wheel scrolls is in Settings, Editor.

“Export current note as PDF” makes A4 pages like the reading view, always light, with text that can be selected,
bookmarks for the headings, and links to the web. Properties are left out, folded callouts are open,
and links to other notes are only text.

The window has no frame from the desktop: drag it by the strip along the top, and resize it at its
edges.

## Settings of the vault

These are read from `.obsidian` when a vault is opened and when the window is used again. What is
chosen in Ape's own settings goes first. Ape writes only the bookmarks and what is chosen for daily
notes and templates there, and sync the settings that it [carries between devices](sync.md).

| | |
|--|--|
| Editor | the name as a title, Vim keys, line numbers, live preview or source, reading view first, readable line length, strict line breaks, tabs or spaces |
| Files and links | shortest, relative or whole paths, `[[ ]]` or Markdown links, where new notes go, excluded files, deleted files to `.trash` or the system's trash |
| Daily notes | folder, format of the name, template (`daily-notes.json`); without them, Ape asks once if the notes look like they have a place of their own; otherwise `YYYY-MM-DD` at the top of the vault. They can be changed in Settings, Daily notes |
| Templates | their folder (`templates.json`); without it, `Templates` |
| Others | accent colour, hotkeys of commands that exist here, types of properties |

Not read: themes and CSS snippets (Ape has its own themes), fonts, and deleting files for good (they go to the system's trash).

`ape 'obsidian://open?vault=Notes&file=Plan'` follows such an address, also with `new`, `search`
and `daily`. The vault has to be one that was opened before.

## Vim mode

Turned on in Settings, Editor, or by the vault. It has motions with counts, operators, text objects,
visual mode by characters, lines and blocks, registers, marks, macros, `.`, search, `:s` and other
commands. `:w`, `:q`, `:e` and `:sp` work on notes, and `gd` or `gf` follows a link.

The file `.obsidian.vimrc` in the vault is read as in the plugin Vimrc Support: `map` and its kin,
`let mapleader`, `set`, and `exmap name obcommand …` for the commands of the app.

## What it keeps outside the vault

| | |
|--|--|
| `~/.config/ape` | settings, last vault, open and recent notes |
| `~/.cache/ape` | index, which can be deleted |
| `~/.local/share/ape/versions` | earlier versions of notes, for 14 days |
| `~/.config/ape/buckets.json` | how vaults are synced, with keys and password, readable only by you, not encrypted |
| `~/.local/share/ape/sync` | what the last sync saw, with the text of notes, for merging |
