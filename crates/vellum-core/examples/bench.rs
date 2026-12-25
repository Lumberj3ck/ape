//! Generates a synthetic vault and times the operations behind startup and search.
//! `cargo run --release -p vellum-core --example bench -- <empty-or-new-dir> [notes]`
use std::{env, fs, hint::black_box, path::Path, time::Instant};
use vellum_core::{Index, fuzzy, search};

const WORDS: &[&str] = &[
    "river", "engine", "paper", "market", "signal", "garden", "theory", "window", "copper", "method",
    "winter", "letter", "system", "bridge", "memory", "planet", "design", "kernel", "travel", "music",
];

fn generate(root: &Path, count: usize) {
    let mut seed = 42u64;
    let mut rnd = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for i in 0..count {
        let dir = root.join(format!("area {}/topic {}", i % 20, i % 200));
        fs::create_dir_all(&dir).unwrap();
        let mut s = format!("---\ntags: [area/{}]\naliases: [Alias {i}]\n---\n# Note {i}\n\n", i % 20);
        for p in 0..12 {
            if p % 4 == 0 {
                s += &format!("## Section {p}\n\n");
            }
            for _ in 0..40 {
                s += WORDS[rnd(WORDS.len())];
                s.push(' ');
            }
            s += &format!("[[Note {}]] and [[Note {}|other]] #{}\n\n", rnd(count), rnd(count), WORDS[rnd(20)]);
        }
        s += "- [ ] open\n- [x] done\n\n```rust\nlet x = \"[[not a link]]\";\n```\n";
        fs::write(dir.join(format!("Note {i}.md")), s).unwrap();
    }
}

fn time<T>(label: &str, runs: usize, mut f: impl FnMut() -> T) -> T {
    let mut ms = Vec::new();
    let mut last = None;
    for _ in 0..runs {
        drop(last.take());
        let t = Instant::now();
        last = Some(black_box(f()));
        ms.push(t.elapsed().as_secs_f64() * 1e3);
    }
    ms.sort_by(f64::total_cmp);
    println!("{label:34} median {:8.2} ms   worst {:8.2} ms", ms[runs / 2], ms[runs - 1]);
    last.unwrap()
}

fn main() {
    let mut args = env::args().skip(1);
    let root = args.next().expect("usage: bench <dir> [notes]");
    let root = Path::new(&root);
    let count = args.next().map_or(10_000, |n| n.parse().unwrap());
    fs::create_dir_all(root).unwrap();
    if fs::read_dir(root).unwrap().next().is_none() {
        generate(root, count);
    }
    let index = time("first scan (no cache)", 5, || Index::scan(root, None).unwrap());
    index.write_cache(root).unwrap();
    println!("  {} files", index.entries.len());
    let cached = time("startup: load saved index", 15, || Index::from_cache(root).unwrap());
    time("background rescan, nothing changed", 15, || Index::scan(root, Some(&cached)).unwrap());
    time("quick switcher, per keystroke", 15, || fuzzy(&index, "note 42", 50));
    time("full-text search, common words", 10, || search(root, &index, "river kernel"));
    time("full-text search, no match", 10, || search(root, &index, "zyzzyva"));
}
