# Changes

## 0.1.4

- What is suggested after `[[` and `#` can be tapped and clicked. The list only comes up while
  typing, and shows up to eight.
- On phones, a tap on a link, a tag or an address in a note follows it instead of starting to write.
  Next to it, it writes, and in the lines being written they are text like the rest.
- Boxes of tasks react to the whole height of their line, and a tap on a table goes to its row.
- The keyboard can be closed in lists and dialogs. Lists that are mostly looked through, such as
  themes and the notes with a tag, no longer open it.
- Nothing is hidden behind the keyboard anymore: the buttons to find and replace, the line that
  creates a note in the switcher, properties, cells of bases and cards of a canvas.
- Holding a card or the ground of a canvas opens its menu on phones, to add, edit, color or delete.
- Deleting a card from its menu no longer ends the app, and cards no longer lag behind what drags them.
- On phones, properties are larger, only the cross removes a tag from them, and a tap on the name of
  one offers to remove it. Headings show the arrow that folds them while the cursor is in them.
- The back button closes an open menu first.
- On Android, the app starts right away when it was closed shortly before. It could show nothing but
  its logo until Android ended what was left of it.
- What was typed right before leaving the app is saved on Android, even if the app is closed at once.
- On Android, the app no longer keeps the processor busy in the background, which used up the battery.

## 0.1.3

- A first app for iPhones, so far only tried on virtual ones. It has to be signed with your own Apple
  ID to install it.
- A tap counts as one when the keyboard corrects a word at the same moment.

## 0.1.2

- Daily notes go to the right folder and use their template on devices that did not get the settings
  of the vault, as with buckets of Self-hosted LiveSync: Ape asks once, and suggests what the notes
  look like.
- A page in the settings for the folder, name and template of daily notes, and the folder of
  templates.
- On phones, files and other lines no longer light up below a finger that scrolls.
- Links completed right after making a note no longer point to the wrong place in vaults with
  relative links.
- Ape now has a licence of its own, MIT.

## 0.1.0

The first release, for Linux (x86-64) and Android (arm64).

- Opens folders of Markdown notes, such as Obsidian vaults, and reads their settings without changing
  them.
- Live preview, reading view and source; links, embeds, callouts, properties, tables, tasks, formulas
  and Mermaid diagrams.
- Graph, canvas, Bases as table, cards, list and board, `tasks` and `dataview` blocks, calendar,
  backlinks, outline, and search with operators.
- Command palette, keys that can be changed, and Vim mode with `.obsidian.vimrc`.
- Sync through an S3-compatible bucket, encrypted end to end, also with buckets of Remotely Save and
  Self-hosted LiveSync; sync with Git on computers.
- 29 themes, export to PDF, earlier versions of notes, and add-ons in WebAssembly.

Known limits: Obsidian's community plugins, themes and CSS snippets do not run; typing gets slow in
notes near 1 MB; the phone app does not sync while it is closed. Ape is young, so keep a backup of
your notes.
