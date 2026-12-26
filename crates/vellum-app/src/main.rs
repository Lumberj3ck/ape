use eframe::egui;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;
use std::{env, fs};
use vellum_app::{settings, ui};

const HELP: &str = "\
Usage: vellum [--startup-time] [VAULT | obsidian://ADDRESS]

Opens VAULT, or the vault used last. An address that Obsidian would open works as well.

  --startup-time  Print the time from launch to the first frame, then exit";

fn main() -> ExitCode {
    let started = Instant::now();
    let mut vault = None;
    let mut address = None;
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
            Some(a) if vellum_app::obsidian::address(a).is_some() => address = Some(a.to_owned()),
            _ => vault = Some(PathBuf::from(arg)),
        }
    }
    let vault = vault.or_else(|| Some(PathBuf::from(fs::read_to_string(settings::folder()?.join("last-vault")).ok()?)));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Vellum")
            .with_app_id("vellum")
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([480.0, 320.0])
            // The strip with the tabs is the top of the window.
            .with_decorations(false),
        ..Default::default()
    };
    let result = eframe::run_native(
        "vellum",
        options,
        Box::new(move |cc| {
            let mut app = ui::App::new(&cc.egui_ctx, vault, settings::folder().map(|f| f.join("settings.json")));
            app.measure_from = measure.then_some(started);
            if let Some(address) = address {
                app.follow_address(&cc.egui_ctx, &address);
            }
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
