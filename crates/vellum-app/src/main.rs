mod editor;
mod ui;
mod workspace;

use eframe::egui;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;
use std::{env, fs};

const HELP: &str = "\
Usage: vellum [--startup-time] [VAULT]

Opens VAULT, or the vault used last.

  --startup-time  Print the time from launch to the first frame, then exit";

fn main() -> ExitCode {
    let started = Instant::now();
    let mut vault = None;
    let mut measure = false;
    for arg in env::args_os().skip(1) {
        match arg.to_str() {
            Some("-h" | "--help") => {
                println!("{HELP}");
                return ExitCode::SUCCESS;
            }
            Some("--startup-time") => measure = true,
            Some(a) if a.starts_with('-') => {
                eprintln!("Unknown option {a}\n\n{HELP}");
                return ExitCode::FAILURE;
            }
            _ => vault = Some(PathBuf::from(arg)),
        }
    }
    let vault = vault.or_else(|| Some(PathBuf::from(fs::read_to_string(last_vault_file()?).ok()?)));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Vellum")
            .with_app_id("vellum")
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([480.0, 320.0]),
        ..Default::default()
    };
    let result = eframe::run_native(
        "vellum",
        options,
        Box::new(move |cc| {
            let mut app = ui::App::new(&cc.egui_ctx, vault);
            app.measure_from = measure.then_some(started);
            Ok(Box::new(app))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vellum: could not open a window: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Remembers which vault to open next time.
fn last_vault_file() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))?;
    Some(base.join("vellum/last-vault"))
}
