//! Everything that can be run from the palette or with keys.

use crate::settings::Settings;
use eframe::egui::{Key, Modifiers};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Palette,
    Switcher,
    Search,
    Settings,
    NewNote,
    NewFolder,
    NewCanvas,
    NewBase,
    Save,
    Close,
    Back,
    Forward,
    NextTab,
    PreviousTab,
    Follow,
    Reading,
    LivePreview,
    Rename,
    Trash,
    DailyNote,
    Template,
    Graph,
    LocalGraph,
    Bookmark,
    Bold,
    Italic,
    Highlight,
    InsertLink,
    ToggleTask,
    Heading,
    LeftPanel,
    RightPanel,
    Theme,
    ChooseTheme,
    OpenOutside,
    OpenVault,
    Split,
    Find,
    Replace,
    Versions,
    RandomNote,
    UniqueNote,
    Duplicate,
    Extract,
    LineUp,
    LineDown,
    DeleteLine,
    Strike,
    Plain,
    Code,
    CopyLink,
    Pdf,
    Fold,
    FoldAll,
    UnfoldAll,
    Workspaces,
    Sync,
    NewTable,
    AddColumn,
    RemoveColumn,
    RemoveRow,
    SortTable,
    Calendar,
    Capture,
    Tidy,
    Bullets,
    Numbers,
    Reopen,
}

impl Command {
    /// Whether one goes on writing after it.
    pub fn edits(self) -> bool {
        use Command::*;
        matches!(
            self,
            NewNote | UniqueNote | Duplicate | Bold | Italic | Highlight | Strike | Plain | Code | InsertLink | ToggleTask | Bullets | Numbers | Heading | LineUp | LineDown | DeleteLine | NewTable | AddColumn | RemoveColumn | RemoveRow | SortTable
        )
    }

    /// Whether it makes sense on a phone, where programs and other windows are out of reach.
    pub fn on_phone(self) -> bool {
        use Command::*;
        !matches!(self, Pdf | Split | NextTab | PreviousTab | Workspaces | Save)
    }
}

pub struct Info {
    pub command: Command,
    pub id: &'static str,
    pub name: &'static str,
    pub keys: &'static str,
    /// Whether it needs an open note.
    pub note: bool,
}

macro_rules! commands {
    ($($command:ident $id:literal $name:literal $keys:literal $note:literal;)*) => {
        pub const COMMANDS: &[Info] = &[$(Info { command: Command::$command, id: $id, name: $name, keys: $keys, note: $note }),*];
    };
}

commands! {
    Palette "command-palette" "Open command palette" "Ctrl+P" false;
    Switcher "switcher" "Open quick switcher" "Ctrl+O" false;
    Search "search" "Search in all notes" "Ctrl+Shift+F" false;
    Settings "settings" "Open settings" "Ctrl+," false;
    NewNote "new-note" "Create new note" "Ctrl+N" false;
    NewFolder "new-folder" "Create new folder" "" false;
    NewCanvas "new-canvas" "Create new canvas" "" false;
    NewBase "new-base" "Create new base" "" false;
    Save "save" "Save current note" "Ctrl+S" true;
    Close "close-tab" "Close current tab" "Ctrl+W" true;
    Reopen "reopen-tab" "Reopen closed tab" "Ctrl+Shift+T" false;
    Back "back" "Go back" "Ctrl+Alt+Left" false;
    Forward "forward" "Go forward" "Ctrl+Alt+Right" false;
    NextTab "next-tab" "Go to next tab" "Ctrl+Tab" true;
    PreviousTab "previous-tab" "Go to previous tab" "Ctrl+Shift+Tab" true;
    Follow "follow-link" "Follow link under cursor" "Alt+Enter" true;
    Reading "toggle-reading" "Toggle reading view" "Ctrl+E" true;
    LivePreview "toggle-live-preview" "Toggle live preview" "" false;
    Rename "rename" "Rename or move current note" "F2" true;
    Trash "trash" "Move current note to trash" "" true;
    DailyNote "daily-note" "Open today's daily note" "" false;
    Template "insert-template" "Insert template" "" true;
    Graph "graph" "Open graph view" "Ctrl+G" false;
    LocalGraph "local-graph" "Open local graph" "" true;
    Bookmark "bookmark" "Bookmark or remove bookmark" "" true;
    Bold "bold" "Toggle bold" "Ctrl+B" true;
    Italic "italic" "Toggle italic" "Ctrl+I" true;
    Highlight "highlight" "Toggle highlight" "" true;
    InsertLink "insert-link" "Insert link" "Ctrl+K" true;
    Heading "heading" "Make line a heading of the next level" "" true;
    ToggleTask "toggle-task" "Toggle checkbox" "Ctrl+Enter" true;
    Bullets "bullet-list" "Toggle bullet list" "" true;
    Numbers "numbered-list" "Toggle numbered list" "" true;
    LeftPanel "left-panel" "Toggle left sidebar" "" false;
    RightPanel "right-panel" "Toggle right sidebar" "" false;
    Theme "toggle-theme" "Switch between light and dark" "" false;
    ChooseTheme "choose-theme" "Choose theme" "" false;
    OpenOutside "open-outside" "Open current note in default program" "" true;
    Split "split" "Show two notes side by side" "Ctrl+\\" true;
    Find "find" "Find in current note" "Ctrl+F" true;
    Replace "replace" "Find and replace in current note" "Ctrl+H" true;
    Versions "versions" "Restore an earlier version of current note" "" true;
    RandomNote "random-note" "Open random note" "" false;
    UniqueNote "unique-note" "Create note named after the current time" "" false;
    Duplicate "duplicate" "Make a copy of current note" "" true;
    Extract "extract" "Move selection to a new note" "" true;
    LineUp "line-up" "Move line up" "Alt+Up" true;
    LineDown "line-down" "Move line down" "Alt+Down" true;
    DeleteLine "delete-line" "Delete line" "Ctrl+Shift+K" true;
    Strike "strikethrough" "Toggle strikethrough" "" true;
    Plain "clear-formatting" "Clear formatting" "" true;
    Code "code" "Toggle code" "" true;
    CopyLink "copy-link" "Copy link to current note" "" true;
    Pdf "export-pdf" "Export current note as PDF" "" true;
    Fold "toggle-fold" "Fold or unfold current section" "Ctrl+Shift+[" true;
    FoldAll "fold-all" "Fold all sections" "" true;
    UnfoldAll "unfold-all" "Unfold all sections" "" true;
    Workspaces "workspaces" "Open or save a workspace" "" false;
    Sync "sync" "Sync vault" "" false;
    Capture "capture" "Add a line to today's note" "Ctrl+Shift+N" false;
    Tidy "tidy" "Tidy up current note" "" true;
    Calendar "calendar" "Show calendar" "" false;
    NewTable "new-table" "Insert table" "" true;
    AddColumn "add-column" "Add column to table" "" true;
    RemoveColumn "remove-column" "Remove column from table" "" true;
    RemoveRow "remove-row" "Remove row from table" "" true;
    SortTable "sort-table" "Sort table by current column" "" true;
    OpenVault "open-vault" "Open another vault" "" false;
}

impl Info {
    pub fn keys<'a>(&'a self, settings: &'a Settings) -> &'a str {
        settings.hotkeys.get(self.id).or_else(|| settings.vault.keys.get(self.id)).map_or(self.keys, String::as_str)
    }
}

/// The command that does what one of Obsidian's does, by the name it has there. These are in the
/// user's own files for keys.
pub fn of_obsidian(id: &str) -> Option<Command> {
    use Command::*;
    Some(match id {
        "command-palette:open" => Palette,
        "switcher:open" => Switcher,
        "global-search:open" => Search,
        "app:open-settings" => Settings,
        "app:open-vault" => OpenVault,
        "app:go-back" => Back,
        "app:go-forward" => Forward,
        "app:delete-file" => Trash,
        "app:toggle-left-sidebar" => LeftPanel,
        "app:toggle-right-sidebar" => RightPanel,
        "theme:switch" | "theme:toggle-light-dark" => Theme,
        "file-explorer:new-file" | "file-explorer:new-file-in-current-tab" | "file-explorer:new-file-in-new-tab" | "workspace:new-tab" => NewNote,
        "file-explorer:new-folder" => NewFolder,
        "file-explorer:move-file" | "workspace:edit-file-title" => Rename,
        "file-explorer:duplicate-file" => Duplicate,
        "canvas:new-file" => NewCanvas,
        "bases:new-file" => NewBase,
        "editor:save-file" => Save,
        "workspace:close" => Close,
        "workspace:next-tab" => NextTab,
        "workspace:previous-tab" => PreviousTab,
        "workspace:split-vertical" | "workspace:split-horizontal" => Split,
        "workspace:export-pdf" => Pdf,
        "workspace:copy-path" | "workspace:copy-url" => CopyLink,
        "workspaces:open-modal" | "workspaces:load" | "workspaces:save" => Workspaces,
        "editor:follow-link" | "editor:open-link-in-new-leaf" | "editor:open-link-in-new-split" => Follow,
        "markdown:toggle-preview" => Reading,
        "editor:toggle-source" => LivePreview,
        "daily-notes" => DailyNote,
        "insert-template" => Template,
        "graph:open" => Graph,
        "graph:open-local" => LocalGraph,
        "bookmarks:bookmark-current-view" => Bookmark,
        "editor:toggle-bold" => Bold,
        "editor:toggle-italics" => Italic,
        "editor:toggle-highlight" => Highlight,
        "editor:toggle-strikethrough" => Strike,
        "editor:toggle-code" => Code,
        "editor:insert-link" | "editor:insert-wikilink" => InsertLink,
        "editor:toggle-checklist-status" => ToggleTask,
        "editor:toggle-bullet-list" => Bullets,
        "editor:toggle-numbered-list" => Numbers,
        "workspace:undo-close-pane" => Reopen,
        "editor:toggle-fold" => Fold,
        "editor:fold-all" => FoldAll,
        "editor:unfold-all" => UnfoldAll,
        "editor:swap-line-up" => LineUp,
        "editor:swap-line-down" => LineDown,
        "editor:delete-paragraph" => DeleteLine,
        "editor:open-search" => Find,
        "editor:open-search-replace" => Replace,
        "editor:insert-table" => NewTable,
        "editor:table-col-after" => AddColumn,
        "editor:table-col-delete" => RemoveColumn,
        "editor:table-row-delete" => RemoveRow,
        "file-recovery:open" => Versions,
        "random-note" => RandomNote,
        "zk-prefixer" => UniqueNote,
        "note-composer:split-file" => Extract,
        "open-with-default-app:open" => OpenOutside,
        _ => return None,
    })
}

/// Reads keys written as `Ctrl+Shift+F`.
pub fn parse_keys(text: &str) -> Option<(Modifiers, Key)> {
    let mut modifiers = Modifiers::NONE;
    let mut key = None;
    for part in text.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "mod" | "cmd" => modifiers |= Modifiers::COMMAND,
            "shift" => modifiers |= Modifiers::SHIFT,
            "alt" => modifiers |= Modifiers::ALT,
            _ if key.is_some() => return None,
            name => {
                let first = name.chars().next()?;
                let name = format!("{}{}", first.to_ascii_uppercase(), &name[first.len_utf8()..]);
                key = Some(Key::from_name(part).or_else(|| Key::from_name(&name))?);
            }
        }
    }
    let key = key?;
    // A plain letter would make it impossible to type.
    let function = key.name().len() > 1 && key.name().starts_with('F');
    (function || modifiers.command || modifiers.alt).then_some((modifiers, key))
}

/// Keys in the order they must be tried: egui lets a shorter combination match while more
/// modifiers are held.
pub fn bindings(settings: &Settings) -> Vec<(Modifiers, Key, Command)> {
    let mut all: Vec<_> = COMMANDS.iter().filter_map(|c| parse_keys(c.keys(settings)).map(|(m, k)| (m, k, c.command))).collect();
    all.sort_by_key(|(m, ..)| std::cmp::Reverse(m.command as u8 + m.shift as u8 + m.alt as u8));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_valid_and_unique() {
        for (i, c) in COMMANDS.iter().enumerate() {
            assert!(c.keys.is_empty() || parse_keys(c.keys).is_some(), "{}", c.keys);
            for other in &COMMANDS[i + 1..] {
                assert!(c.id != other.id && c.command != other.command && (c.keys.is_empty() || c.keys != other.keys), "{}", c.id);
            }
        }
        assert_eq!(parse_keys("shift+ctrl+f"), Some((Modifiers::COMMAND | Modifiers::SHIFT, Key::F)));
        for bad in ["", "a", "Shift+A", "Ctrl", "Ctrl+A+B", "Ctrl+nope", "é"] {
            assert_eq!(parse_keys(bad), None, "{bad}");
        }
    }

    #[test]
    fn hotkeys_can_be_changed_and_removed() {
        let mut s = Settings::default();
        s.hotkeys.insert("graph".into(), "Alt+G".into());
        s.hotkeys.insert("bold".into(), String::new());
        let all = bindings(&s);
        assert!(all.contains(&(Modifiers::ALT, Key::G, Command::Graph)));
        assert!(!all.iter().any(|b| b.2 == Command::Bold));
        assert!(all[0].0.command && (all[0].0.shift || all[0].0.alt));
    }
}
