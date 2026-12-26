use super::*;

/// Runs keys on a text whose cursor is at `|`, and shows where it is afterwards.
struct Try {
    vim: Vim,
    text: String,
    effects: Vec<Effect>,
}

impl Try {
    fn new(text: &str) -> Self {
        let at = text.find('|').unwrap_or(0);
        let text = text.replacen('|', "", 1);
        let mut vim = Vim::default();
        vim.look("a.md", &text, &(at..at), at);
        Self { vim, text, effects: Vec::new() }
    }

    fn keys(&mut self, keys: &str) -> &mut Self {
        let page = Page { path: "a.md", hidden: &[], seen: 0..self.text.len(), lines: 10, row: &|_, _| None };
        for key in keys::read(keys) {
            let mut effects = self.vim.press(key, &mut self.text, &page);
            if effects.contains(&Effect::Paste) {
                effects.extend(self.vim.pasted("clip", &mut self.text, &page));
            }
            self.effects.extend(effects);
            let (selection, at) = self.vim.selection(&self.text);
            assert!(self.text.is_char_boundary(selection.start) && self.text.is_char_boundary(selection.end));
            self.vim.look("a.md", &self.text, &selection, at);
        }
        self
    }

    fn shown(&self) -> String {
        let mut text = self.text.clone();
        text.insert(self.vim.at, '|');
        text
    }
}

fn check(before: &str, keys: &str, after: &str) {
    let mut t = Try::new(before);
    t.keys(keys);
    assert_eq!(t.shown(), after, "{keys} on {before:?}");
}

#[test]
fn moving() {
    check("|one two\nthree", "w", "one |two\nthree");
    check("|one two\nthree", "$", "one tw|o\nthree");
    check("|one two\nthree", "llll", "one |two\nthree");
    check("one tw|o\nab\nthree", "jj", "one two\nab\nthre|e");
    check("one tw|o\nab\nthree x", "jj", "one two\nab\nthree |x");
    check("|one\nab\nthree", "$jj", "one\nab\nthre|e");
    check("|a\nb\nc", "G", "a\nb\n|c");
    check("a\nb\n|c", "gg", "|a\nb\nc");
    check("|a\nb\nc", "2G", "a\n|b\nc");
    check("|a.b(c)", "f(", "a.b|(c)");
    check("|a.b.c.d", "f.;", "a.b|.c.d");
    check("|a.b.c.d", "t.;", "a.|b.c.d");
    check("|(a [b] c)", "%", "(a [b] c|)");
    check("ä|öü", "l", "äö|ü");
    check("ä|öü", "h", "|äöü");
    check("|a\n\nb\n\nc", "}}", "a\n\nb\n|\nc");
    check("# A\n|text\n# B\n", "]]", "# A\ntext\n|# B\n");
}

#[test]
fn deleting_and_changing() {
    check("|one two three", "dw", "|two three");
    check("|one two three", "2dw", "|three");
    check("one |two\nthree", "dw", "one| \nthree");
    check("|one two", "cwx<Esc>", "|x two");
    check("one |two three", "ciwxy<Esc>", "one x|y three");
    check("one t|wo three", "daw", "one |three");
    check("say \"he|llo\" now", "ci\"x<Esc>", "say \"|x\" now");
    check("[[no|te]] x", "di[", "[[|]] x");
    check("a **bo|ld** c", "di*", "a **|** c");
    check("a\n|b\nc", "dd", "a\n|c");
    check("a\nb\n|c", "dd", "a\n|b");
    check("|a\nb\nc", "2dd", "|c");
    check("|a\nb\nc", "dj", "|c");
    check("|a", "dd", "|");
    check("a\nb|b\nc", "ccx<Esc>", "a\n|x\nc");
    check("\tab|c", "S<Esc>", "|\t");
    check("ab|cd", "D", "a|b");
    check("ab|cd", "x", "ab|d");
    check("abc|d", "x", "ab|c");
    check("|abcd", "3x", "|d");
    check("|a b", "~", "A| b");
    check("|abc", "rx", "|xbc");
    check("|abc", "2rx", "x|xc");
    check("|abc", "RXY<Esc>", "X|Yc");
    check("|one\n  two", "J", "one| two");
    check("|one two", "gUiw", "|ONE two");
    check("|a\nb", ">>", "\t|a\nb");
    check("\t|a", "<lt><lt>", "|a");
    check("n 0|7", "<C-a>", "n 0|8");
    check("|n -1", "3<C-a>", "n |2");
    check("one |two three", "db", "|two three");
    check("a (b|c) d", "da(", "a | d");
}

#[test]
fn writing() {
    check("|b", "iaa<Esc>", "a|ab");
    check("b|c", "Ax<Esc>", "bc|x");
    check("  b|c", "Ix<Esc>", "  |xbc");
    check("|a", "ob<Esc>", "a\n|b");
    check("|a", "Ob<Esc>", "|b\na");
    check("- [x] a|b", "oc<Esc>", "- [x] ab\n- [ ] |c");
    check("|b", "3iab<Esc>", "ababa|bb");
    check("|a b c", "cwx<Esc>w.", "x |x c");
    check("|a\nb\nc", "A!<Esc>j.j.", "a!\nb!\nc|!");
    check("|a b c", "dw.", "|c");
    check("|ab\ncd", "xj.", "b\n|d");
}

#[test]
fn copying() {
    check("|a\nb", "yyp", "a\n|a\nb");
    check("|a\nb", "yyjP", "a\n|a\nb");
    check("|one two", "yiwwP", "one on|etwo");
    check("|ab", "xp", "b|a");
    check("|a\nb\nc", "ddp", "b\n|a\nc");
    check("|one two", "\"ayiww\"byiw0\"bP", "tw|oone two");
    check("|a\nb", "\"ayyj\"Ayy\"ap", "a\nb\n|a\nb");
    check("|a\nb\nc", "yyjdd\"0p", "a\nc\n|a");
    check("|one two", "\"_dwP", "|two");
    check("|a", "\"+p", "acli|p");
    let mut t = Try::new("|one two");
    t.keys("\"+yiw");
    assert_eq!(t.effects, [Effect::Copy("one".into())]);
    // What is copied stays in its register after it took the place of something.
    check("|a b", "yiwwviwp", "a |a");
}

#[test]
fn selecting() {
    check("|one two", "ved", "| two");
    check("|one two", "vey$p", "one twoon|e");
    check("|a\nb\nc", "Vjd", "|c");
    check("a|bc", "vU", "a|Bc");
    check("|abc def", "wviwcx<Esc>", "abc |x");
    check("|ab\ncd\nef", "<C-v>jd", "|b\nd\nef");
    check("|ab\ncd\nef", "<C-v>jjIx<Esc>", "|xab\nxcd\nxef");
    check("|ab\nc\nef", "<C-v>jj$Ax<Esc>", "ab|x\ncx\nefx");
    check("|ab\ncd", "<C-v>jcxy<Esc>", "x|yb\nxyd");
    check("|abc", "vlrx", "|xxc");
    check("|a\nb\nc", "Vj>", "\t|a\n\tb\nc");
    check("|ab cd", "vlo<Esc>", "|ab cd");
    check("|abcd", "vl<Esc>$gvd", "|cd");
    check("|a\nb\nc\nd", "Vjdj.", "|c");
    let mut t = Try::new("|one two");
    t.keys("ve");
    assert_eq!(t.vim.selection(&t.text), (0..3, 3));
}

#[test]
fn undoing() {
    check("|one two", "dwdwuu", "|one two");
    check("|one two", "dwdwuu<C-r>", "|two");
    check("|a", "ofoo<Esc>u", "|a");
    check("|a b", "cwfoo<Esc>u<C-r>", "|foo b");
    let mut t = Try::new("|a");
    t.keys("x");
    // Something else changed the note.
    t.text = "new".into();
    t.keys("lu");
    assert_eq!(t.text, "");
    t.keys("u");
    assert_eq!(t.text, "a");
}

#[test]
fn looking() {
    check("|foo bar foo", "/foo<CR>", "foo bar |foo");
    check("|foo bar foo", "/foo<CR>n", "|foo bar foo");
    check("foo |bar foo", "?foo<CR>", "|foo bar foo");
    check("|foo bar foo", "*", "foo bar |foo");
    check("|foo foobar foo", "*", "foo foobar |foo");
    check("|Foo foo", "/Foo<CR>", "|Foo foo");
    check("|a [[b]]", "/[[<CR>", "a |[[b]]");
    let mut t = Try::new("|foo bar foo");
    t.keys("/bar<CR>");
    assert!(t.vim.lit().is_some());
    t.keys(":noh<CR>");
    assert!(t.vim.lit().is_none());
    t.keys("n");
    assert!(t.vim.lit().is_some());
}

#[test]
fn commands() {
    check("|a\nb\nc", ":2<CR>", "a\n|b\nc");
    check("|a\nb\nc", ":2d<CR>", "a\n|c");
    check("|a a\na a", ":s/a/b/<CR>", "|b a\na a");
    check("|a a\na a", ":%s/a/b/g<CR>", "b b\n|b b");
    check("|a a\na a", ":%s/a/b/g<CR>u", "|a a\na a");
    check("|john doe", ":s/\\(\\w\\+\\)/x/<CR>", "|john doe");
    check("|john doe", ":s/(\\w+) (\\w+)/\\2, \\1/<CR>", "|doe, john");
    check("|a\nb\nab", ":g/a/d<CR>", "|b");
    check("|a\nb\nab", ":v/a/d<CR>", "a\n|ab");
    check("|a\nb\nab", ":g/a/norm Ax<CR>", "ax\nb\nab|x");
    check("|a\nb\nab", ":g/a/norm Ax<CR>u", "|a\nb\nab");
    check("|a\nb\nc", ":m$<CR>", "b\nc\n|a");
    check("a\nb\n|c", ":m0<CR>", "|c\na\nb");
    check("|a\nb", ":t.<CR>", "a\n|a\nb");
    check("|c\nb\na", ":sort<CR>", "|a\nb\nc");
    check("|a\nb\nc", "Vj:s/$/!/<CR>", "a!\n|b!\nc");
    check("|a\nb\nc", "Vj:norm Ax<CR>", "ax\nb|x\nc");
    let mut t = Try::new("|a");
    t.keys(":wq<CR>");
    assert_eq!(t.effects, [Effect::Run(Command::Save), Effect::Run(Command::Close)]);
    t.effects.clear();
    t.keys(":e Some note<CR>:obcommand app:go-back<CR>:what<CR>");
    assert_eq!(t.effects, [Effect::Open("Some note".into()), Effect::Run(Command::Back), Effect::Say("Not a command: what".into())]);
}

#[test]
fn recordings() {
    check("|a\nb\nc", "qaA!<Esc>jq2@a", "a!\nb!\nc!|".replace("c!|", "c|!").as_str());
    check("|a b c d", "qqdwq@q@@", "|d");
    let mut t = Try::new("|a");
    t.keys("qa");
    assert!(t.vim.status().0.contains("@a"));
}

#[test]
fn own_keys() {
    let mut t = Try::new("|one two\nthree");
    let unknown = t.vim.configure("\" a comment\nlet mapleader = \" \"\nnmap H ^\nnmap L $\nnnoremap j gj\nnmap <leader>w :w<CR>\nimap jj <Esc>\nexmap back obcommand app:go-back\nnmap gb :back<CR>\nset clipboard=unnamed\nexmap wiki surround [[ ]]\nmap gw :wiki<CR>\nsource other");
    assert_eq!(unknown, ["source other"]);
    t.keys("L");
    assert_eq!(t.shown(), "one tw|o\nthree");
    t.keys("H");
    assert_eq!(t.shown(), "|one two\nthree");
    t.keys("<Space>wgb");
    assert_eq!(t.effects, [Effect::Run(Command::Save), Effect::Run(Command::Back)]);
    t.keys("gw");
    assert_eq!(t.text, "[[one]] two\nthree");
    t.effects.clear();
    t.keys("yy");
    assert_eq!(t.effects, [Effect::Copy("[[one]] two\n".into())]);
    // The letters typed before are taken away again.
    t.keys("0i");
    let page = Page { path: "a.md", hidden: &[], seen: 0..5, lines: 10, row: &|_, _| None };
    assert!(t.vim.insert('j', &mut t.text, &page).is_none());
    t.keys("j");
    assert!(t.vim.insert('j', &mut t.text, &page).is_some());
    assert_eq!((t.vim.mode, t.text.as_str()), (Mode::Normal, "[[one]] two\nthree"));
}

#[test]
fn keys_that_wait_for_more() {
    let mut t = Try::new("|a b");
    t.vim.configure("nmap dx :w<CR>\nnmap ,, w\nnmap a b\nnmap b a");
    t.keys("dw");
    assert_eq!(t.shown(), "|b");
    t.keys(",");
    assert!(t.vim.is_waiting());
    let page = Page { path: "a.md", hidden: &[], seen: 0..1, lines: 10, row: &|_, _| None };
    t.vim.go_on(&mut t.text, &page);
    assert!(!t.vim.is_waiting());
    // These lead to each other, which must end.
    t.keys("a");
}

#[test]
fn folded_lines_are_passed() {
    let mut text = "# A\nhidden\n# B".to_owned();
    let mut vim = Vim::default();
    vim.look("a.md", &text, &(0..0), 0);
    let hidden = 4..11;
    let page = Page { path: "a.md", hidden: std::slice::from_ref(&hidden), seen: 0..14, lines: 10, row: &|_, _| None };
    vim.press(Key::Char('j'), &mut text, &page);
    assert_eq!(vim.at, 11);
    vim.press(Key::Char('k'), &mut text, &page);
    assert_eq!(vim.at, 0);
}

/// Whatever is typed, nothing breaks.
#[test]
fn any_keys() {
    let all: Vec<Key> = keys::read("hjklwbeWBE0^$GgdcyxXpPuiaoOIArRsSvVJ~.%;,fFtTnN*#/?:<Esc><Esc><Esc><Esc><CR><C-v><C-a><C-r><C-d>{}()[]\"'`mq@123zé \u{1F600}><lt>&UDCYHLMs/a/b/");
    let mut seed = 7_u64;
    for _ in 0..300 {
        let mut t = Try::new("# Ä title\n\n- [ ] a **b** (c)\n\t- dé [[f]] 12\n\n```\nx\n```\n\u{1F600} end");
        for _ in 0..120 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let key = all[(seed >> 33) as usize % all.len()].clone();
            let page = Page { path: "a.md", hidden: &[], seen: 0..t.text.len(), lines: 10, row: &|_, _| None };
            t.vim.press(key, &mut t.text, &page);
            if t.text.len() > 20_000 {
                break;
            }
            assert!(t.text.is_char_boundary(t.vim.at), "{}", t.vim.at);
            let (selection, at) = t.vim.selection(&t.text);
            t.vim.look("a.md", &t.text, &selection, at);
        }
    }
}
