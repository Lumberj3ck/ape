//! Syncs a folder once, without the app:
//! `ENDPOINT=… BUCKET=… FOLDER=… KEY=… SECRET=… PASSWORD=… cargo run --example sync -- VAULT STATE`

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use vellum_sync::{Config, Run, run};

fn main() {
    let set = |name: &str| std::env::var(name).unwrap_or_default();
    let config = Config { endpoint: set("ENDPOINT"), region: set("REGION"), bucket: set("BUCKET"), folder: set("FOLDER"), key: set("KEY"), secret: set("SECRET"), password: set("PASSWORD") };
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [root, state] = &paths[..] else { panic!("usage: sync VAULT STATE") };
    let started = std::time::Instant::now();
    match run(&Run { config: &config, root, state, delete_many: false, progress: &|_, _| {}, stop: &AtomicBool::new(false) }) {
        Ok(report) => println!("{report:?}\n{:.2?}", started.elapsed()),
        Err(e) => {
            eprintln!("{e:?}");
            std::process::exit(1);
        }
    }
}
