<p align="center"><img src="docs/images/logo.svg" width="112" alt=""></p>
<h1 align="center">Ape</h1>
<p align="center">A fast, native notes app for Obsidian vaults. No web engine, one program file, for Linux, Android and iPhones.</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/dark.png">
  <img src="docs/images/reading.png" alt="A note with a picture, a callout and a diagram, between the list of files and the outline">
</picture>

Ape opens a folder of plain Markdown files, such as the one you already use with Obsidian, and leaves
it as it is. It is written in Rust and shows its first frame in about a tenth of a second, also with
10,000 notes.

- **Markdown as you know it:** live preview and reading view, `[[links]]`, embeds, callouts, properties,
  tables, tasks, formulas, Mermaid diagrams.
- **Ways to look at notes:** graph, canvas, Bases, `tasks` and `dataview` blocks, calendar, backlinks,
  search with operators.
- **For the keyboard:** a command palette for everything, keys you can change, and a Vim mode that reads
  `.obsidian.vimrc`.
- **Sync through a bucket of your own,** encrypted end to end, that also works with buckets of the
  plugins Remotely Save and Self-hosted LiveSync.
- **29 themes,** light and dark, and export to PDF.
- **Add-ons** in WebAssembly, which can only do what you allow.

| | |
|:-:|:-:|
| ![Cards of a base, with a picture on each](docs/images/base.png) | ![Tasks from all notes, a table made by a query, and a calendar](docs/images/tasks.png) |
| Bases: cards, tables, lists and boards | Tasks and queries over all notes |
| ![A canvas with cards that are connected](docs/images/canvas.png) | ![The graph of notes and their links](docs/images/graph.png) |
| Canvas | Graph |

<p align="center">
  <img src="docs/images/phone.png" width="260" alt="The Android app with a light theme">
  &nbsp;&nbsp;
  <img src="docs/images/phone-dark.png" width="260" alt="The Android app with a dark theme">
</p>
<p align="center">The Android app is the same program with a layout for phones.</p>

## Install

From the [latest release](https://github.com/Lumberj3ck/ape/releases/latest):

| | |
|--|--|
| Debian, Ubuntu, Mint | the `.deb`, then `sudo apt install ./ape-*.deb` |
| Other Linux systems, x86-64 with glibc 2.35 or newer | the `.tar.gz`, which has the program `ape` in it |
| Android 11 or newer, arm64 | the `.apk`, see [Android](docs/android.md) |
| iPhones with iOS 16 or newer | the `.ipa` from version 0.1.3 on, to be signed with your own Apple ID, see [iPhone](docs/iphone.md) |

`ape ~/Notes` opens a folder. Without one, `ape` opens the vault used last.

To build it instead, with [Rust](https://rustup.rs) 1.92 or newer and a C compiler:

```sh
git clone https://github.com/Lumberj3ck/ape && cd ape
cargo build --release
target/release/ape docs/demo    # the vault in the pictures
target/release/ape ~/Notes      # your own
```

Ape is young, so keep a backup of your notes.

## Read more

- [Guide](docs/guide.md): what notes can have, settings, Vim mode, where things are kept
- [Sync between devices](docs/sync.md)
- [Android](docs/android.md)
- [iPhone](docs/iphone.md)
- [Features from plugins, and add-ons](docs/plugins.md)
- [Changes](CHANGELOG.md), and [how releases are made](packaging/README.md)

## Speed

Measured on an Intel i5-9300H with a made-up vault of 10,000 notes (40 MB), on a virtual display
without a graphics card.

| | |
|--|--:|
| Start to first frame | about 110 ms |
| Memory | 185 MB |
| First scan of the vault, once | about 260 ms |
| Quick switcher, each key | 3 ms |
| Search in all text | 32–48 ms |
| Key press in a note of 10 KB / 100 KB / 1 MB | 2 ms / 16 ms / 185 ms |

Obsidian was not measured, so these are not a comparison. To measure it yourself:

```sh
cargo run --release -p ape-core --example bench -- /tmp/bench-vault
target/release/ape --startup-time /tmp/bench-vault
```

## Not there

- Obsidian's community plugins, themes and CSS snippets. The most used plugins are
  [built in](docs/plugins.md) instead.
- Obsidian Sync and Publish, which are private services.
- Several windows, slides, audio recording, a map view for Bases, and building the filters of a base
  from a menu (edit them as text with `Ctrl+E`).
- Fast typing in notes near 1 MB.
- An app for iPhones. On computers, only Linux has been tried.

## Working on it

| | |
|--|--|
| `crates/ape-core` | Markdown, the index, search, queries and bases, without a window |
| `crates/ape-app` | the window, and everything in it |
| `crates/ape-sync` | sync with buckets |
| `crates/ape-android` | what Android needs around the app |
| `crates/ape-ios` | the same for iPhones |
| `addons` | the library for add-ons, and an example |

```sh
cargo test --workspace
APE_SHOTS=$PWD/docs/images cargo test -p ape pictures_of_the_readme -- --ignored   # needs a graphics driver
```

## Credits

The look and most themes are after [MarkText](https://github.com/marktext/marktext) (MIT). Notes are
in [Open Sans](https://github.com/googlefonts/opensans) (Apache 2.0), the rest in
[Inter](https://github.com/rsms/inter) (OFL), and the icons are from [Lucide](https://lucide.dev) (ISC).
Their licences are in [`crates/ape-app/fonts`](crates/ape-app/fonts).

The logo and the portraits in the demo vault were made with an image generator.

Ape is not made by or connected with Obsidian. It was written from public material: the published
plugin API, the JSON Canvas specification, the help pages, and what plugins do. No code of Obsidian
was used.

## Licence

[MIT](LICENSE). What is built in keeps its own licences, which come with every download.
