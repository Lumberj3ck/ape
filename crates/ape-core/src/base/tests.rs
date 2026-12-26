use super::*;
use std::fs;

fn vault() -> (tempfile::TempDir, Index) {
    let d = tempfile::tempdir().unwrap();
    for (p, t) in [
        ("Books/Dune.md", "---\nprice: 10\nage: 4\nstatus: done\ntags: [book/scifi]\nauthor: \"[[Herbert]]\"\nread: 2024-02-28\nsite: https://a.b/c\n---\n[[Textbook]]"),
        ("Books/Emma.md", "---\nprice: 5.5\nage: 2\nstatus: open\ntags: book\nlist: [3, 1, 2]\nread: 2024-01-05T10:30\ndeep: {a: {b: 7}}\n---\n"),
        ("Herbert.md", "#person"),
        ("Textbook.md", "---\nstatus: open\n---\n#book"),
        ("pic.png", ""),
    ] {
        let p = d.path().join(p);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, t).unwrap();
    }
    let i = Index::scan(d.path(), None).unwrap();
    (d, i)
}

fn now() -> Zoned {
    "2024-03-01T12:00:00[UTC]".parse().unwrap()
}

fn about(index: &Index, path: &str, formula: &str) -> String {
    let base = Base::parse("formulas:\n  ppu: (price / age).toFixed(2)\n  loop: formula.loop2\n  loop2: formula.loop + 1\n").unwrap();
    let now = now();
    let row = Row::new(&base, index, &now, index.find(path).unwrap(), index.find("Herbert.md"));
    match expr::parse(formula).and_then(|e| row.eval(&e, Locals::default())) {
        Ok(v) => v.text(index),
        Err(e) => format!("! {e}"),
    }
}

#[test]
fn formulas() {
    let (_d, i) = vault();
    for (formula, want) in [
        ("1 + 2 * 3 - -4", "11"), ("(1 + 2) * 3 % 5", "4"), ("0.1 + 0.2", "0.3"), ("!true || 1 < 2 && 'a' != \"b\"", "true"), ("price * age", "40"),
        ("if(price > 5, \"dear \" + price, \"cheap\")", "dear 10"), ("if(missing, 1)", ""), ("missing / 2", ""), ("missing > 1", "false"), ("formula.ppu", "2.50"),
        ("formula.loop", "! the formula “loop” needs its own result"), ("note.price", "10"), ("note[\"price\"]", "10"), ("PRICE", "10"),
        ("file.name", "Dune.md"), ("file.basename + \"/\" + file.ext + file.folder", "Dune/mdBooks"), ("file.tags", "#book/scifi"), ("file.links.length", "2"),
        ("file.hasTag(\"book\")", "true"), ("file.hasTag('#person', 'boo')", "false"), ("file.inFolder(\"Books\") && !file.inFolder(\"Boo\")", "true"),
        ("file.hasLink(\"Textbook\")", "true"), ("file.hasLink(this)", "true"), ("file.hasProperty('price')", "true"), ("author == this", "true"),
        ("author == link(\"Herbert\")", "true"), ("[author].contains(this.file)", "true"), ("this.file.name", "Herbert.md"), ("author.asFile().path", "Herbert.md"),
        ("read.year + read.month", "2026"), ("read + \"1M\"", "2024-03-28"), ("read + '1 day' + '2 days'", "2024-03-02"), ("date(\"2024-12-01\") + \"1M\" + \"4h\" + \"3m\"", "2025-01-01 04:03:00"),
        ("today() - read", "2 days"), ("(now() - read).days", "2.5"), ("now() - '1 week' < read", "true"), ("read.format(\"D MMM YYYY\")", "28 Feb 2024"), ("read.relative()", "3 days ago"),
        ("now().time()", "12:00:00"), ("now().date()", "2024-03-01"), ("now() + (duration('1d') * 2)", "2024-03-03 12:00:00"), ("read == \"2024-02-28\"", "true"),
        ("\"hello\".contains(\"ell\")", "true"), ("\"hello\".containsAll(\"h\", \"x\")", "false"), ("\"hello world\".title()", "Hello World"), ("\"hello\".slice(1, 4)", "ell"), ("\"hello\".slice(-2)", "lo"),
        ("\"a:b:c\".replace(/:/, \"-\")", "a-b:c"), ("\"a:b:c\".replace(/:/g, \"-\")", "a-b-c"), ("\"a:b:c\".replace(\":\", \"\")", "abc"),
        ("\"John Smith\".replace(/(\\w+) (\\w+)/, \"$2, $1st\")", "Smith, Johnst"), ("\"a,b,c\".split(\",\", 2).join(\"+\")", "a+b"), ("\"a1b22\".split(/\\d+/)", "a, b, "),
        ("\"ab\".repeat(2).reverse()", "baba"), ("/abc/.matches(\"xabcx\")", "true"), ("/[/]a/i.matches(\"/A\")", "true"), ("6 / 2 / 3", "1"),
        ("[1,2,3,4].filter(value > 2).map(value * 10 + index)", "30, 41"), ("[1,2,3].reduce(acc + value, 0)", "6"), ("[3, 1, 2].sort().reverse()", "3, 2, 1"),
        ("[1,[2,3]].flat().length", "3"), ("[1,2,2].unique()", "1, 2"), ("[1,2,3][1]", "2"), ("[1,2,3].containsAny(3,4)", "true"), ("[1,2].map([10,20].map(value + index))", "10, 21, 10, 21"),
        ("(2.5).round() + (2.3333).round(2)", "5.33"), ("(-2.1).abs().ceil()", "3"), ("max(1, 5, 3) - min(4, 2)", "3"), ("number(\"3.4\") + number(true)", "4.4"), ("number('x')", "! “x” is not a number"),
        ("list(status).contains(\"done\")", "true"), ("list(missing).isEmpty()", "true"), ("missing.isEmpty()", "true"), ("!missing.contains('x')", "true"), ("price.isType(\"number\")", "true"),
        ("link(\"Emma\", \"E\")", "E"), ("site.startsWith(\"https\")", "true"), ("html(\"<b>x</b> y\")", "x y"), ("escapeHTML('<')", "&lt;"), ("file.properties.keys().length", "7"),
        ("nope()", "! there is no function “nope”"), ("1 +", "! this formula ends too early"), ("1 2", "! two values follow each other"), ("\"a", "! a quote is not closed"), ("(1", "! “)” is missing"),
        ("'a' * 2", "! “*” does not work with a string and a number"), ("\"x\".repeat(1000000000)", "! this text is too long"),
    ] {
        assert_eq!(about(&i, "Books/Dune.md", formula), want, "{formula}");
    }
    assert_eq!(about(&i, "Books/Emma.md", "deep.a.b + list.sort()[0]"), "8");
    assert_eq!(about(&i, "pic.png", "file.ext + file.tags.length + status"), "png0");
    let many = |s: &str, n: usize| s.repeat(n);
    for odd in [many("(", 9999), many("-", 9999), many("1+", 9999) + "1", many("[", 9999), many("!", 59) + "1", many("a.", 500) + "a", many("1+", 200) + "1"] {
        about(&i, "pic.png", &odd);
    }
    let nested = format!("[1,2,3,4,5,6,7,8,9]{}", ".map([1,2,3,4,5,6,7,8,9]".repeat(12) + &")".repeat(12));
    about(&i, "pic.png", &nested);
}

#[test]
fn views() {
    let (_d, i) = vault();
    let base = Base::parse(
        r#"
filters:
  or:
    - file.hasTag("book")
    - not:
        - file.ext == "md"
        - file.ext == "png"
formulas:
  ppu: "price / age"
properties:
  status: {displayName: Status}
  formula.ppu:
    displayName: Per year
summaries:
  rounded: values.mean().round(1)
views:
  - type: table
    name: All
    order: [file.name, note.status, price, formula.ppu]
    sort:
      - property: price
        direction: DESC
    summaries: {price: Sum, formula.ppu: rounded, note.status: Unique}
  - type: cards
    name: Groups
    filters: 'status != "x"'
    groupBy: {property: note.status, direction: DESC}
    limit: 2
  - type: kanban
    groupBy: {property: status}
    groupOrder: [done, later, null]
"#,
    )
    .unwrap();
    let show = |t: &Table| {
        let group = |g: &Group| {
            let name = g.value.as_ref().map_or(String::new(), |v| format!("<{}>", v.text(&i)));
            name + &g.rows.iter().map(|r| r.cells.iter().map(|c| c.as_ref().map_or("!".into(), |v| v.text(&i))).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("|")
        };
        t.groups.iter().map(group).collect::<Vec<_>>().join(";")
    };
    let table = |view, sort: Option<&(String, bool)>, only| base.table(view, sort, only, &i, None, &now());
    let all = table(0, None, "");
    assert_eq!(show(&all), "Dune.md done 10 2.5|Emma.md open 5.5 2.75|Textbook.md open  ");
    assert_eq!(all.columns.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["file name", "Status", "price", "Per year"]);
    let summaries: Vec<_> = all.groups[0].summaries.iter().map(|s| s.as_ref().map(|s| s.1.as_str())).collect();
    assert_eq!(summaries, [None, Some("2"), Some("15.5"), Some("2.6")]);
    assert_eq!(show(&table(0, Some(&("price".into(), false)), "")), "Emma.md open 5.5 2.75|Dune.md done 10 2.5|Textbook.md open  ");
    assert_eq!(show(&table(0, None, "OPEN")), "Emma.md open 5.5 2.75|Textbook.md open  ");
    let groups = table(1, None, "");
    assert_eq!((show(&groups).as_str(), groups.total), ("<open>Emma.md;<done>Dune.md", 3));
    assert_eq!(show(&table(2, None, "")), "<done>Dune.md;<later>;<>");
    assert_eq!(base.views[2].name, "kanban");
}

#[test]
fn odd_files() {
    let (_d, i) = vault();
    assert_eq!(Base::parse("").unwrap().table(0, None, "", &i, None, &now()).total, 5);
    for (bad, why) in [("- a", "not a base"), ("a: [", "not valid YAML"), ("filters: '1 +'", "cannot be read"), ("filters: {xor: []}", "xor")] {
        assert!(Base::parse(bad).err().unwrap().contains(why), "{bad}");
    }
    for odd in ["views: 3", "views: [1, null]", "views:\n  - order: [[1]]\n    limit: -1\n    groupBy: 3", "formulas: [1]", "filters:\n  and:", "summaries: {a: 1}"] {
        if let Ok(b) = Base::parse(odd) {
            b.table(7, None, "", &i, Some(0), &now());
        }
    }
}
