//! Prints how long the engine takes with a vault: `speed FOLDER`.

use std::path::Path;
use std::time::Instant;
use vellum_core::{Base, Index, search};

fn time<T>(what: &str, mut f: impl FnMut() -> T) -> T {
    let mut all: Vec<f64> = (0..9).map(|_| { let t = Instant::now(); f(); t.elapsed().as_secs_f64() * 1e3 }).collect();
    all.sort_by(f64::total_cmp);
    println!("{what}: {:.1} ms", all[4]);
    f()
}

fn main() {
    let folder = std::env::args().nth(1).expect("a folder");
    let root = Path::new(&folder);
    let index = time("first scan", || Index::scan(root, None).unwrap());
    time("scan again", || Index::scan(root, Some(&index)).unwrap());
    for q in ["note", "line:(note link) -path:x", "[tags] OR task-todo:a", "file:12"] {
        println!("  {} results", time(q, || search(root, &index, q)).len());
    }
    let base = Base::parse("filters:\n  and: ['file.ext == \"md\"', 'file.links.length > 0']\nformulas: {a: 'file.size / 2 + file.links.length'}\nviews: [{order: [file.name, formula.a, file.tags, file.mtime], sort: [{property: formula.a}]}]").unwrap();
    let now = jiff::ZonedDateTime::now();
    println!("  {} rows", time("base", || base.table(0, None, "", &index, None, &now)).total);
}
