//! HTML in notes, as far as it is used there: enough to show it as other text, and nothing that
//! runs or loads something.

use crate::document::{Align, Block, Inline, Item, Look, Target};

/// Deeper than anything written by hand.
const DEPTH: usize = 60;

enum Node<'a> {
    Text(&'a str),
    Tag { name: String, tag: &'a str, inside: Vec<Node<'a>>, closed: bool },
}

/// One tag: its name in lower case, and whether it is a closing one.
pub fn name(tag: &str) -> (String, bool) {
    let inner = tag.trim_start_matches('<');
    let (inner, closes) = inner.strip_prefix('/').map_or((inner, false), |i| (i, true));
    let end = inner.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(inner.len());
    (inner[..end].to_ascii_lowercase(), closes)
}

/// The value of `name="value"` in a tag.
pub fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name).map(|i| from + i) {
        from = i + name.len();
        if !lower[..i].ends_with(|c: char| c.is_whitespace() || matches!(c, '"' | '\'')) {
            continue;
        }
        let Some(rest) = tag[from..].trim_start().strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let value = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next(),
            _ => rest.split(|c: char| c.is_whitespace() || c == '>').next(),
        };
        return value.map(entities);
    }
    None
}

/// The color and background that a tag sets.
pub fn colors(tag: &str) -> (Option<[u8; 3]>, bool) {
    let style = attribute(tag, "style").unwrap_or_default().to_ascii_lowercase();
    let mut own = attribute(tag, "color").and_then(|c| color(&c));
    let mut behind = false;
    for (name, value) in style.split(';').filter_map(|s| s.split_once(':')) {
        match name.trim() {
            "color" => own = color(value).or(own),
            "background" | "background-color" => behind = !matches!(value.trim(), "none" | "transparent"),
            _ => {}
        }
    }
    (own, behind)
}

fn color(text: &str) -> Option<[u8; 3]> {
    let text = text.trim().to_ascii_lowercase();
    if let Some(hex) = text.strip_prefix('#') {
        let n = u32::from_str_radix(hex.get(..hex.len().min(6))?, 16).ok()?;
        return match hex.len() {
            3 | 4 => {
                let n = if hex.len() == 4 { n >> 4 } else { n };
                Some([(n >> 8 & 15) as u8 * 17, (n >> 4 & 15) as u8 * 17, (n & 15) as u8 * 17])
            }
            6 | 8 => Some([(n >> 16) as u8, (n >> 8) as u8, n as u8]),
            _ => None,
        };
    }
    if let Some(all) = text.strip_prefix("rgb").and_then(|t| t.trim_start_matches('a').trim().strip_prefix('(')) {
        let mut parts = all.trim_end_matches(')').split([',', ' ', '/']).filter(|p| !p.is_empty()).map(|p| p.parse::<f32>().map(|n| n.clamp(0.0, 255.0) as u8));
        return Some([parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?]);
    }
    Some(match text.as_str() {
        "red" => [229, 60, 60],
        "green" => [46, 160, 67],
        "blue" => [66, 120, 235],
        "yellow" => [222, 184, 40],
        "orange" => [235, 140, 40],
        "purple" => [150, 80, 200],
        "violet" => [190, 120, 230],
        "pink" => [240, 130, 170],
        "brown" => [150, 90, 50],
        "cyan" | "aqua" => [40, 190, 200],
        "teal" => [30, 150, 140],
        "magenta" | "fuchsia" => [220, 70, 200],
        "lime" => [110, 210, 60],
        "gold" => [220, 175, 40],
        "tomato" => [255, 99, 71],
        "crimson" => [220, 20, 60],
        "navy" => [60, 80, 170],
        "gray" | "grey" => [130, 130, 130],
        "silver" | "lightgray" | "lightgrey" => [192, 192, 192],
        "white" => [255, 255, 255],
        "black" => [0, 0, 0],
        _ => return None,
    })
}

/// Reads `&amp;` and the like.
pub fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|e| *e < 12);
        let found = end.and_then(|end| {
            let c = match &rest[1..end] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                "ndash" => '–',
                "mdash" => '—',
                "hellip" => '…',
                "copy" => '©',
                "times" => '×',
                "rarr" => '→',
                "larr" => '←',
                name => {
                    let n = name.strip_prefix('#')?;
                    let n = n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |h| u32::from_str_radix(h, 16).ok())?;
                    char::from_u32(n)?
                }
            };
            Some((c, end + 1))
        });
        let (c, len) = found.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[len..];
    }
    out + rest
}

fn is_empty(name: &str) -> bool {
    matches!(name, "br" | "hr" | "img" | "input" | "meta" | "link" | "wbr" | "source" | "col" | "embed" | "track" | "area" | "base")
}

type Open<'a> = (String, &'a str, Vec<Node<'a>>);

/// Ends the innermost tag.
fn close(stack: &mut Vec<Open>, closed: bool) {
    if stack.len() > 1 && let Some((name, tag, inside)) = stack.pop() {
        stack.last_mut().unwrap().2.push(Node::Tag { name, tag, inside, closed });
    }
}

fn read(html: &str) -> Vec<Node<'_>> {
    let mut stack: Vec<Open> = vec![(String::new(), "", Vec::new())];
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        if i > 0 {
            stack.last_mut().unwrap().2.push(Node::Text(&rest[..i]));
        }
        rest = &rest[i..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |e| &rest[e + 3..]);
            continue;
        }
        let (name, closes) = name(rest);
        let end = rest.find('>').filter(|_| !name.is_empty() || rest.starts_with("<!") || rest.starts_with("<?"));
        let Some(end) = end else {
            stack.last_mut().unwrap().2.push(Node::Text(&rest[..1]));
            rest = &rest[1..];
            continue;
        };
        let tag = &rest[..=end];
        rest = &rest[end + 1..];
        if name.is_empty() {
            continue;
        }
        if closes {
            if let Some(at) = stack.iter().rposition(|s| s.0 == name) {
                while stack.len() > at {
                    let last = stack.len() == at + 1;
                    close(&mut stack, last);
                    if stack.len() == 1 {
                        break;
                    }
                }
            }
            continue;
        }
        // What these hold is not for reading.
        if matches!(name.as_str(), "script" | "style" | "template" | "noscript") {
            let ends = format!("</{name}");
            rest = rest.to_ascii_lowercase().find(&ends).map_or("", |e| &rest[e..]);
            continue;
        }
        // These end when another one starts.
        let ends: &[&str] = match name.as_str() {
            "li" => &["li"],
            "tr" => &["tr", "td", "th"],
            "td" | "th" => &["td", "th"],
            "p" => &["p"],
            _ => &[],
        };
        while stack.len() > 1 && ends.contains(&stack.last().unwrap().0.as_str()) {
            close(&mut stack, true);
        }
        if is_empty(&name) || tag.ends_with("/>") || stack.len() > DEPTH {
            stack.last_mut().unwrap().2.push(Node::Tag { name, tag, inside: Vec::new(), closed: true });
        } else {
            stack.push((name, tag, Vec::new()));
        }
    }
    if !rest.is_empty() {
        stack.last_mut().unwrap().2.push(Node::Text(rest));
    }
    while stack.len() > 1 {
        close(&mut stack, false);
    }
    stack.pop().unwrap().2
}

/// How a tag changes the text in it. Whether it was one that does.
pub fn change(look: &mut Look, name: &str, tag: &str) -> bool {
    match name {
        "b" | "strong" => look.strong = true,
        "i" | "em" | "cite" | "var" | "dfn" => look.emphasis = true,
        "u" | "ins" => look.underline = true,
        "s" | "del" | "strike" => look.strike = true,
        "mark" => look.highlight = true,
        "code" | "samp" | "tt" => look.code = true,
        "kbd" => look.key = true,
        "sup" => (look.raised, look.lowered) = (true, false),
        "sub" => (look.raised, look.lowered) = (false, true),
        "span" | "font" => {
            let (color, behind) = colors(tag);
            look.color = color.or(look.color);
            look.highlight |= behind;
        }
        _ => return false,
    }
    true
}

pub fn target(address: &str) -> Target {
    let scheme = address.split_once(':').is_some_and(|(s, _)| s.len() > 1 && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)));
    if scheme || address.starts_with("//") {
        Target::Web(address.to_owned())
    } else {
        Target::Vault(percent_encoding::percent_decode_str(address).decode_utf8_lossy().into_owned())
    }
}

/// A picture, or something else that has an address.
pub fn embed(tag: &str) -> Option<Inline> {
    let target = target(&attribute(tag, "src")?);
    let number = |name| attribute(tag, name).and_then(|w| w.trim_end_matches("px").trim().parse::<f32>().ok());
    let label = match (number("width"), number("height")) {
        (Some(w), Some(h)) => format!("{w}x{h}"),
        (Some(w), None) => w.to_string(),
        _ => attribute(tag, "alt").unwrap_or_default(),
    };
    Some(Inline::Embed { target, label })
}

#[derive(Default)]
struct Out {
    blocks: Vec<Block>,
    text: Vec<Inline>,
}

impl Out {
    fn flush(&mut self) {
        let mut text = std::mem::take(&mut self.text);
        while matches!(text.last(), Some(Inline::Break)) {
            text.pop();
        }
        if let Some(Inline::Text { text: t, .. }) = text.last_mut() {
            t.truncate(t.trim_end().len());
        }
        if text.iter().any(|t| !matches!(t, Inline::Text { text, .. } if text.trim().is_empty())) {
            self.blocks.push(Block::Paragraph(text));
        }
    }

    fn add(&mut self, text: &str, look: Look, link: Option<&Target>) {
        // Line ends and more than one space mean the same as one space.
        let starts = text.starts_with(char::is_whitespace);
        let ends = text.ends_with(char::is_whitespace);
        let mut words = text.split(|c: char| c.is_whitespace() && c != '\u{a0}').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
        let fresh = match self.text.last() {
            None | Some(Inline::Break) => true,
            Some(Inline::Text { text, .. }) => text.ends_with(' '),
            _ => false,
        };
        if words.is_empty() {
            if fresh {
                return;
            }
            words.push(' ');
        } else {
            if starts && !fresh {
                words.insert(0, ' ');
            }
            if ends {
                words.push(' ');
            }
        }
        let text = entities(&words);
        match self.text.last_mut() {
            Some(Inline::Text { text: t, look: l, link: k }) if *l == look && k.as_ref() == link => t.push_str(&text),
            _ => self.text.push(Inline::Text { text, look, link: link.cloned() }),
        }
    }

    fn walk(&mut self, nodes: &[Node], look: Look, link: Option<&Target>) {
        for node in nodes {
            let (name, tag, inside, closed) = match node {
                Node::Text(text) => {
                    self.add(text, look, link);
                    continue;
                }
                Node::Tag { name, tag, inside, closed } => (name.as_str(), *tag, inside, *closed),
            };
            let mut inner = look;
            if change(&mut inner, name, tag) {
                self.walk(inside, inner, link);
                continue;
            }
            match name {
                "br" => self.text.push(Inline::Break),
                "a" => {
                    let to = attribute(tag, "href").map(|h| target(&h));
                    self.walk(inside, look, to.as_ref().or(link));
                }
                "img" | "video" | "audio" | "iframe" | "embed" | "source" => {
                    self.text.extend(embed(tag));
                    self.walk(inside, look, link);
                }
                "hr" => {
                    self.flush();
                    self.blocks.push(Block::Rule);
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    self.flush();
                    self.walk(inside, Look { strong: true, ..look }, link);
                    self.flush();
                }
                "pre" => {
                    self.flush();
                    self.blocks.push(Block::Code { language: String::new(), text: entities(&plain(inside)).trim_matches('\n').to_owned() });
                }
                "ul" | "ol" => {
                    self.flush();
                    let items = inside.iter().filter_map(|n| match n {
                        Node::Tag { name, inside, .. } if name == "li" => Some(Item { task: None, blocks: within(inside, look, link) }),
                        _ => None,
                    });
                    let start = (name == "ol").then(|| attribute(tag, "start").and_then(|s| s.parse().ok()).unwrap_or(1));
                    self.blocks.push(Block::List { start, items: items.collect() });
                }
                "blockquote" => {
                    self.flush();
                    self.blocks.push(Block::Quote(within(inside, look, link)));
                }
                "table" => {
                    self.flush();
                    let mut rows = Vec::new();
                    table(inside, look, &mut rows);
                    if !rows.is_empty() {
                        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
                        self.blocks.push(Block::Table { align: vec![Align::None; columns], rows });
                    }
                }
                "details" => {
                    self.flush();
                    let summary = |n: &&Node| matches!(n, Node::Tag { name, .. } if name == "summary");
                    let title = match inside.iter().find(summary) {
                        Some(Node::Tag { inside, .. }) => match within(inside, look, link).into_iter().next() {
                            Some(Block::Paragraph(text)) => text,
                            _ => Vec::new(),
                        },
                        _ => Vec::new(),
                    };
                    let title = if title.is_empty() { vec![Inline::Text { text: "Details".into(), look, link: None }] } else { title };
                    let mut body = Out::default();
                    for n in inside.iter().filter(|n| !summary(n)) {
                        body.walk(std::slice::from_ref(n), look, link);
                    }
                    body.flush();
                    if closed {
                        self.blocks.push(Block::Callout { kind: "details".into(), title, folded: Some(attribute(&tag.replace(" open", " open=1"), "open").is_none()), body: body.blocks });
                    } else {
                        // What belongs to it are other blocks, which it cannot fold.
                        self.blocks.push(Block::Paragraph(title));
                        self.blocks.extend(body.blocks);
                    }
                }
                "title" | "head" | "input" | "button" | "select" | "svg" | "object" => {}
                _ => {
                    let block = matches!(name, "p" | "div" | "section" | "article" | "center" | "header" | "footer" | "figure" | "figcaption" | "main" | "aside" | "nav" | "dl" | "dt" | "dd" | "body" | "html" | "form" | "summary");
                    if block {
                        self.flush();
                    }
                    self.walk(inside, look, link);
                    if block {
                        self.flush();
                    }
                }
            }
        }
    }
}

fn plain(nodes: &[Node]) -> String {
    nodes.iter().map(|n| match n {
        Node::Text(t) => (*t).to_owned(),
        Node::Tag { name, .. } if name == "br" => "\n".into(),
        Node::Tag { inside, .. } => plain(inside),
    }).collect()
}

fn within(nodes: &[Node], look: Look, link: Option<&Target>) -> Vec<Block> {
    let mut out = Out::default();
    out.walk(nodes, look, link);
    out.flush();
    out.blocks
}

fn table(nodes: &[Node], look: Look, rows: &mut Vec<Vec<Vec<Inline>>>) {
    for node in nodes {
        let Node::Tag { name, inside, .. } = node else { continue };
        if name != "tr" {
            table(inside, look, rows);
            continue;
        }
        let cells = inside.iter().filter_map(|n| match n {
            Node::Tag { name, inside, .. } if name == "td" || name == "th" => {
                let mut text = Vec::new();
                for block in within(inside, look, None) {
                    if let Block::Paragraph(t) = block {
                        if !text.is_empty() {
                            text.push(Inline::Break);
                        }
                        text.extend(t);
                    }
                }
                Some(text)
            }
            _ => None,
        });
        rows.push(cells.collect());
    }
}

/// The first `<details>` that does not end in this text, or `</details>` that does not begin in
/// it: where it is, and whether it is the first kind.
pub fn details(html: &str) -> Option<(usize, bool)> {
    let lower = html.to_ascii_lowercase();
    let mut open = Vec::new();
    for (at, _) in lower.match_indices('<') {
        let rest = &lower[at + 1..];
        if rest.starts_with("details") {
            open.push(at);
        } else if rest.starts_with("/details") && open.pop().is_none() {
            return Some((at, false));
        }
    }
    open.first().map(|at| (*at, true))
}

/// Takes the `<summary>` from the start of what is in a `<details>`.
pub fn summary(html: &str) -> (Vec<Inline>, &str) {
    let lower = html.to_ascii_lowercase();
    let named = || vec![Inline::Text { text: "Details".into(), look: Look::default(), link: None }];
    let Some(end) = lower.find("</summary>").filter(|_| lower.trim_start().starts_with("<summary")) else { return (named(), html) };
    match blocks(&html[..end]).into_iter().next() {
        Some(Block::Paragraph(text)) => (text, &html[end + 10..]),
        _ => (named(), &html[end + 10..]),
    }
}

/// A piece of HTML that stands on its own.
pub fn blocks(html: &str) -> Vec<Block> {
    within(&read(html), Look::default(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(blocks: &[Block]) -> String {
        let inline = |t: &[Inline]| t.iter().map(|t| match t {
            Inline::Text { text, .. } => text.clone(),
            Inline::Break => "/".into(),
            Inline::Embed { target: Target::Vault(t) | Target::Web(t) | Target::Note(t), label } => format!("!{t}({label})"),
        }).collect::<String>();
        blocks.iter().map(|b| match b {
            Block::Paragraph(t) => format!("p {}", inline(t)),
            Block::List { items, start } => format!("list{start:?}[{}]", items.iter().map(|i| words(&i.blocks)).collect::<Vec<_>>().join("; ")),
            Block::Callout { title, folded, body, .. } => format!("{folded:?} {} [{}]", inline(title), words(body)),
            Block::Table { rows, .. } => rows.iter().map(|r| r.iter().map(|c| inline(c)).collect::<Vec<_>>().join("|")).collect::<Vec<_>>().join("/"),
            Block::Code { text, .. } => format!("code {text:?}"),
            Block::Rule => "rule".into(),
            _ => "?".into(),
        }).collect::<Vec<_>>().join(" · ")
    }

    #[test]
    fn pieces_of_html() {
        for (html, want) in [
            ("<div class=\"a\">é <b>x</b><!-- <no> --></div>\n<broken", "p é x · p <broken"),
            ("<details>\n<summary>More</summary>\nIn\n it<br>b\n</details>", "Some(true) More [p In it/b]"),
            ("<details open><p>x</p></details>", "Some(false) Details [p x]"),
            ("<details>\n<summary>More</summary>\n", "p More"),
            ("<ul><li>a<li>b <i>c</i></ul><ol><li>d</ol>", "listNone[p a; p b c] · listSome(1)[p d]"),
            ("<table><tr><th>a<th>b</tr><tr><td>1</td><td>2</td></tr></table>", "a|b/1|2"),
            ("<img src='a%20b.png' width=100><hr/>", "p !a b.png(100) · rule"),
            ("<script>if (a < b) {}</script>ok <style>x", "p ok"),
            ("<pre>a &lt; b\n  c</pre>", "code \"a < b\\n  c\""),
            ("5 < 6 &amp; <p>7", "p 5 < 6 & · p 7"),
            ("</b></div>", ""),
            ("<", "p <"),
        ] {
            assert_eq!(words(&blocks(html)), want, "{html}");
        }
        blocks(&"<div>".repeat(100_000));
        blocks(&"</p><li>".repeat(20_000));
    }

    #[test]
    fn attributes_and_colors() {
        assert_eq!(attribute("<a data-href=\"x\" href='y z'>", "href").as_deref(), Some("y z"));
        assert_eq!(attribute("<a href=q>", "href").as_deref(), Some("q"));
        assert_eq!(colors("<span style=\"color: #f00; background:yellow\">"), (Some([255, 0, 0]), true));
        assert_eq!(colors("<font color='rgb(1, 2,3)'>").0, Some([1, 2, 3]));
        assert_eq!(colors("<span style='color:nope'>").0, None);
        assert_eq!(colors("<span style='color:#é1'>").0, None);
    }
}
