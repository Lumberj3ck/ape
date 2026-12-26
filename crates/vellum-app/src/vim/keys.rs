//! What sequences of keys in Vim's normal and visual mode mean.

use crate::commands::Command;

#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Escape,
    Enter,
    Back,
    Delete,
    Tab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    /// What was typed in insert mode, after deleting this many letters. Only in recordings.
    Typed(usize, String),
}

/// Reads keys as they are written in mappings, such as `<C-d>zz`.
pub fn read(text: &str) -> Vec<Key> {
    let mut keys = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '<' && let Some(end) = rest.find('>') {
            let name = rest[1..end].to_ascii_lowercase();
            let key = match name.as_str() {
                "esc" => Some(Key::Escape),
                "cr" | "enter" | "return" => Some(Key::Enter),
                "bs" | "backspace" => Some(Key::Back),
                "del" => Some(Key::Delete),
                "tab" => Some(Key::Tab),
                "space" | "leader" => Some(Key::Char(if name == "space" { ' ' } else { '\\' })),
                "up" => Some(Key::Up),
                "down" => Some(Key::Down),
                "left" => Some(Key::Left),
                "right" => Some(Key::Right),
                "home" => Some(Key::Home),
                "end" => Some(Key::End),
                "pageup" => Some(Key::PageUp),
                "pagedown" => Some(Key::PageDown),
                "lt" => Some(Key::Char('<')),
                "bar" => Some(Key::Char('|')),
                "bslash" => Some(Key::Char('\\')),
                _ => name.strip_prefix("c-").and_then(|r| r.chars().next().filter(|_| r.chars().count() == 1)).map(|c| if c == '[' { Key::Escape } else { Key::Ctrl(c) }),
            };
            if let Some(key) = key {
                keys.push(key);
                rest = &rest[end + 1..];
                continue;
            }
        }
        keys.push(Key::Char(c));
        rest = &rest[c.len_utf8()..];
    }
    keys
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    /// By a line on the screen, of which a long line of text has several.
    RowUp,
    RowDown,
    Word(bool),
    WordEnd(bool),
    Back(bool),
    BackEnd(bool),
    Start,
    FirstText,
    End,
    LastText,
    Column,
    /// The first or last line, or the one that was counted.
    First,
    Last,
    /// The first letter, some lines away.
    Below,
    Above,
    /// Of this line, or as many below it as counted.
    Here,
    Find { letter: char, till: bool, back: bool },
    Again(bool),
    Paragraph(bool),
    Sentence(bool),
    Match,
    Top,
    Middle,
    Bottom,
    /// The next match of the last search, or the one before.
    Next(bool),
    /// The word under the cursor: backwards, and as a part of others as well.
    Star { back: bool, part: bool },
    Mark { name: char, line: bool },
    Heading(bool),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Delete,
    Change,
    Yank,
    Right,
    Left,
    Lower,
    Upper,
    Swap,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Motion(Motion),
    Object(char, bool),
    Lines,
    Selection,
    /// As much as was selected before: lines, and letters in the last one.
    Same { lines: usize, letters: usize, whole: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Insert {
    Before,
    After,
    LineStart,
    LineEnd,
    Above,
    Below,
    /// Where it was left the last time.
    Last,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Visual {
    Letters,
    Lines,
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Move(Motion),
    Operate(Op, Target),
    Object(char, bool),
    Insert(Insert),
    Overwrite,
    Put { before: bool, behind: bool },
    Undo,
    Redo,
    Repeat,
    Join(bool),
    Replace(char),
    Swap,
    Visual(Visual),
    /// The other end of the selection.
    Turn,
    Reselect,
    Record(char),
    Play(char),
    SetMark(char),
    Scroll(At),
    /// By some lines, with the cursor or, for single ones, without it.
    Page { down: bool, half: bool },
    Line(bool),
    /// Starts to write a command or something to look for.
    Ask(char),
    /// Opens, closes or toggles what is under a heading.
    Fold(char),
    Add(i64),
    Run(Command),
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cmd {
    pub count: Option<usize>,
    pub register: Option<char>,
    pub act: Act,
}

#[derive(Debug, PartialEq)]
pub enum Step {
    /// The keys are the beginning of something. `letter` is set if any key can come next, which
    /// has no other meaning then. `motion` if one is expected.
    More { letter: bool, motion: bool },
    Bad,
    Do(Cmd),
}

struct Reader<'a> {
    keys: std::slice::Iter<'a, Key>,
    letter: bool,
    motion: bool,
}

impl Reader<'_> {
    fn next(&mut self) -> Option<Key> {
        self.keys.next().cloned()
    }

    /// A letter that stands for itself.
    fn letter(&mut self) -> Option<char> {
        self.letter = true;
        let key = match self.next()? {
            Key::Char(c) => c,
            Key::Enter => '\n',
            Key::Tab => '\t',
            // It cannot be one, which ends the command.
            _ => '\0',
        };
        self.letter = false;
        Some(key)
    }

    fn count(&mut self) -> Option<usize> {
        let mut n: Option<usize> = None;
        while let Some(Key::Char(c @ '0'..='9')) = self.keys.as_slice().first() {
            if *c == '0' && n.is_none() {
                break;
            }
            n = Some((n.unwrap_or(0) * 10 + *c as usize - '0' as usize).min(99_999));
            self.next();
        }
        n
    }
}

/// `visual` says whether something is selected.
pub fn parse(keys: &[Key], visual: bool) -> Step {
    let mut reader = Reader { keys: keys.iter(), letter: false, motion: false };
    match command(&mut reader, visual) {
        None => Step::More { letter: reader.letter, motion: reader.motion },
        Some(None) => Step::Bad,
        Some(Some(cmd)) => Step::Do(cmd),
    }
}

/// Nothing if there have to be more keys.
#[allow(clippy::option_option)]
fn command(r: &mut Reader, visual: bool) -> Option<Option<Cmd>> {
    let mut count = r.count();
    let mut register = None;
    while r.keys.as_slice().first() == Some(&Key::Char('"')) {
        r.next();
        register = Some(r.letter()?);
        count = r.count().or(count);
    }
    let key = r.next()?;
    let run = |act| Some(Some(Cmd { count, register, act }));
    // Without one it can still be a motion.
    let op = |c: char| Some(match c {
        'd' => Op::Delete,
        'c' => Op::Change,
        'y' => Op::Yank,
        '>' => Op::Right,
        '<' => Op::Left,
        _ => return None,
    });
    let on = |op| Act::Operate(op, Target::Selection);
    use Act::*;
    match key {
        Key::Escape => run(Leave),
        Key::Ctrl(c) => match c {
            'c' => run(Leave),
            'd' | 'u' => run(Page { down: c == 'd', half: true }),
            'f' | 'b' => run(Page { down: c == 'f', half: false }),
            'e' | 'y' => run(Line(c == 'e')),
            'r' => run(Redo),
            'z' if !visual => run(Undo),
            'v' | 'q' => run(Visual(self::Visual::Block)),
            'a' => run(Add(1)),
            'x' => run(Add(-1)),
            'o' => run(Run(Command::Back)),
            'i' => run(Run(Command::Forward)),
            _ => Some(None),
        },
        Key::Char(c) => {
            if let Some(op) = op(c) {
                return if visual { run(on(op)) } else { operator(r, op, c, count, register) };
            }
            match c {
                'x' if visual => run(on(Op::Delete)),
                'X' | 'D' if visual => run(on(Op::Delete)),
                's' | 'S' | 'R' | 'C' if visual => run(on(Op::Change)),
                'Y' if visual => run(on(Op::Yank)),
                '~' if visual => run(on(Op::Swap)),
                'u' if visual => run(on(Op::Lower)),
                'U' if visual => run(on(Op::Upper)),
                'o' | 'O' if visual => run(Turn),
                'i' | 'a' if visual => {
                    let name = r.letter()?;
                    run(Object(name, c == 'a'))
                }
                'I' if visual => run(Insert(self::Insert::Before)),
                'A' if visual => run(Insert(self::Insert::After)),
                'x' => run(Operate(Op::Delete, Target::Motion(Motion::Right))),
                'X' => run(Operate(Op::Delete, Target::Motion(Motion::Left))),
                'D' => run(Operate(Op::Delete, Target::Motion(Motion::End))),
                'C' => run(Operate(Op::Change, Target::Motion(Motion::End))),
                's' => run(Operate(Op::Change, Target::Motion(Motion::Right))),
                'S' => run(Operate(Op::Change, Target::Lines)),
                'Y' => run(Operate(Op::Yank, Target::Lines)),
                '~' => run(Swap),
                'i' => run(Insert(self::Insert::Before)),
                'a' => run(Insert(self::Insert::After)),
                'I' => run(Insert(self::Insert::LineStart)),
                'A' => run(Insert(self::Insert::LineEnd)),
                'o' => run(Insert(self::Insert::Below)),
                'O' => run(Insert(self::Insert::Above)),
                'R' => run(Overwrite),
                'p' | 'P' => run(Put { before: c == 'P', behind: false }),
                'u' => run(Undo),
                'U' => run(Undo),
                '.' => run(Repeat),
                'J' => run(Join(true)),
                'r' => {
                    let to = r.letter()?;
                    if to == '\0' { Some(None) } else { run(Replace(to)) }
                }
                'v' => run(Visual(self::Visual::Letters)),
                'V' => run(Visual(self::Visual::Lines)),
                'q' => {
                    let name = r.letter()?;
                    run(Record(name))
                }
                '@' => {
                    let name = r.letter()?;
                    run(Play(name))
                }
                'm' => {
                    let name = r.letter()?;
                    run(SetMark(name))
                }
                ':' | '/' | '?' => run(Ask(c)),
                '&' => run(Ask('&')),
                'z' => match r.next()? {
                    Key::Char('z' | '.') => run(Scroll(At::Middle)),
                    Key::Char('t') | Key::Enter => run(Scroll(At::Top)),
                    Key::Char('b' | '-') => run(Scroll(At::Bottom)),
                    Key::Char(c @ ('a' | 'o' | 'c' | 'O' | 'C' | 'A' | 'M' | 'R')) => run(Fold(c)),
                    _ => Some(None),
                },
                'Z' => match r.next()? {
                    Key::Char('Z' | 'Q') => run(Run(Command::Close)),
                    _ => Some(None),
                },
                'g' => match r.next()? {
                    Key::Char(c @ ('u' | 'U' | '~')) => {
                        let op = match c {
                            'u' => Op::Lower,
                            'U' => Op::Upper,
                            _ => Op::Swap,
                        };
                        if visual { run(on(op)) } else { operator(r, op, c, count, register) }
                    }
                    Key::Char('J') => run(Join(false)),
                    Key::Char('v') => run(Reselect),
                    Key::Char('i') => run(Insert(self::Insert::Last)),
                    Key::Char('p') => run(Put { before: false, behind: true }),
                    Key::Char('P') => run(Put { before: true, behind: true }),
                    Key::Char('t') => run(Run(Command::NextTab)),
                    Key::Char('T') => run(Run(Command::PreviousTab)),
                    Key::Char('d' | 'f' | 'x') => run(Run(Command::Follow)),
                    Key::Char(c) => match after_g(c) {
                        Some(m) => run(Move(m)),
                        None => Some(None),
                    },
                    _ => Some(None),
                },
                _ => match motion(r, Key::Char(c))? {
                    Some(m) => run(Move(m)),
                    None => Some(None),
                },
            }
        }
        Key::Delete if visual => run(on(Op::Delete)),
        Key::Delete => run(Operate(Op::Delete, Target::Motion(Motion::Right))),
        Key::PageUp | Key::PageDown => run(Page { down: key == Key::PageDown, half: false }),
        key => match motion(r, key)? {
            Some(m) => run(Move(m)),
            None => Some(None),
        },
    }
}

/// What an operator works on.
#[allow(clippy::option_option)]
fn operator(r: &mut Reader, op: Op, own: char, before: Option<usize>, register: Option<char>) -> Option<Option<Cmd>> {
    r.motion = true;
    let after = r.count();
    let count = match (before, after) {
        (None, None) => None,
        (a, b) => Some((a.unwrap_or(1) * b.unwrap_or(1)).min(99_999)),
    };
    let run = |target| Some(Some(Cmd { count, register, act: Act::Operate(op, target) }));
    let key = r.next()?;
    r.motion = false;
    match key {
        Key::Char(c) if c == own => run(Target::Lines),
        Key::Char(c @ ('i' | 'a')) => {
            let name = r.letter()?;
            run(Target::Object(name, c == 'a'))
        }
        Key::Char('g') => match r.next()? {
            // `gUgU`, and so on.
            Key::Char(c) if c == own => run(Target::Lines),
            Key::Char(c) => match after_g(c) {
                Some(m) => run(Target::Motion(m)),
                None => Some(None),
            },
            _ => Some(None),
        },
        key => match motion(r, key)? {
            Some(m) => run(Target::Motion(m)),
            None => Some(None),
        },
    }
}

fn after_g(c: char) -> Option<Motion> {
    Some(match c {
        'g' => Motion::First,
        'e' => Motion::BackEnd(false),
        'E' => Motion::BackEnd(true),
        '_' => Motion::LastText,
        'j' => Motion::RowDown,
        'k' => Motion::RowUp,
        '0' => Motion::Start,
        '$' => Motion::End,
        '*' => Motion::Star { back: false, part: true },
        '#' => Motion::Star { back: true, part: true },
        _ => return None,
    })
}

#[allow(clippy::option_option)]
fn motion(r: &mut Reader, key: Key) -> Option<Option<Motion>> {
    use Motion::*;
    Some(Some(match key {
        Key::Left | Key::Back => Left,
        Key::Right => Right,
        Key::Up => Up,
        Key::Down => Down,
        Key::Home => Start,
        Key::End => Motion::End,
        Key::Enter => Below,
        Key::Char(c) => match c {
            'h' => Left,
            'l' | ' ' => Right,
            'k' => Up,
            'j' => Down,
            'w' | 'W' => Word(c == 'W'),
            'e' | 'E' => WordEnd(c == 'E'),
            'b' | 'B' => Motion::Back(c == 'B'),
            '0' => Start,
            '^' => FirstText,
            '$' => Motion::End,
            '|' => Column,
            'G' => Last,
            '+' => Below,
            '-' => Above,
            '_' => Here,
            'f' | 'F' | 't' | 'T' => Find { letter: r.letter()?, till: matches!(c, 't' | 'T'), back: matches!(c, 'F' | 'T') },
            ';' | ',' => Again(c == ','),
            '}' | '{' => Paragraph(c == '}'),
            ')' | '(' => Sentence(c == ')'),
            '%' => Match,
            'H' => Top,
            'M' => Middle,
            'L' => Bottom,
            'n' | 'N' => Next(c == 'n'),
            '*' | '#' => Star { back: c == '#', part: false },
            '\'' | '`' => Mark { name: r.letter()?, line: c == '\'' },
            ']' | '[' => match r.next()? {
                Key::Char(']' | '[') => Heading(c == ']'),
                _ => return Some(None),
            },
            _ => return Some(None),
        },
        _ => return Some(None),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequences() {
        let step = |t: &str| parse(&read(t), false);
        let cmd = |count, register, act| Step::Do(Cmd { count, register, act });
        assert_eq!(step("2d3w"), cmd(Some(6), None, Act::Operate(Op::Delete, Target::Motion(Motion::Word(false)))));
        assert_eq!(step("\"a3yy"), cmd(Some(3), Some('a'), Act::Operate(Op::Yank, Target::Lines)));
        assert_eq!(step("ci\""), cmd(None, None, Act::Operate(Op::Change, Target::Object('"', false))));
        assert_eq!(step("gUU"), cmd(None, None, Act::Operate(Op::Upper, Target::Lines)));
        assert_eq!(step("10"), Step::More { letter: false, motion: false });
        assert_eq!(step("0"), cmd(None, None, Act::Move(Motion::Start)));
        assert_eq!(step("d"), Step::More { letter: false, motion: true });
        assert_eq!(step("f"), Step::More { letter: true, motion: false });
        assert_eq!(step("dt"), Step::More { letter: true, motion: false });
        assert_eq!(step("dq"), Step::Bad);
        assert_eq!(parse(&read("aw"), true), cmd(None, None, Act::Object('w', true)));
        assert_eq!(read("<C-d>z<lt>a>"), [Key::Ctrl('d'), Key::Char('z'), Key::Char('<'), Key::Char('a'), Key::Char('>')]);
        assert_eq!(read("<nope>")[0], Key::Char('<'));
    }
}
