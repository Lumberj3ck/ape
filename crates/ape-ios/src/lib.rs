//! Starts the app on iPhones, and passes messages between it and what is written in Swift.

#![cfg(target_os = "ios")]

use ape_app::touch::Touch;
use ape_app::ui::{App, Ask, Message, Phone};
use eframe::egui::{self, TouchPhase, pos2};
use eframe::egui_wgpu::WgpuSetup;
use std::ffi::{CStr, CString, OsStr, c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;
use std::sync::mpsc::{Receiver, Sender, channel};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// What Swift says goes in here, also before the app runs.
static SAY: Mutex<Option<(Sender<Message>, egui::Context)>> = Mutex::new(None);
static EARLY: Mutex<Vec<Message>> = Mutex::new(Vec::new());

unsafe extern "C" {
    /// The other side of `ape_say`.
    fn ape_hear(what: *const c_char, text: *const c_char, a: i32, b: i32, c: i32, d: i32);
    /// Gives Swift the view that everything is drawn in.
    fn ape_view(view: *mut c_void);
}

/// Writes down what is said, to find out why something went wrong in a test. It has what is typed
/// in it, so only if it is asked for.
fn trace(line: impl FnOnce() -> String) {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("APE_TRACE").is_some());
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    if *ON {
        eprintln!("{:8.3} {}", START.elapsed().as_secs_f32(), line());
    }
}

fn say(message: Message) {
    trace(|| format!("> {message:?}"));
    match &*SAY.lock().unwrap() {
        Some((say, ctx)) => {
            let _ = say.send(message);
            ctx.request_repaint();
        }
        None => EARLY.lock().unwrap().push(message),
    }
}

/// How much larger than usual everything is, and so what places on the screen are divided by.
fn zoom() -> f32 {
    SAY.lock().unwrap().as_ref().map_or(1.0, |(_, ctx)| ctx.zoom_factor())
}

/// # Safety
/// `text` must be a string that ends with a zero.
unsafe fn read(text: *const c_char) -> String {
    // SAFETY: the caller promises it.
    unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
}

/// # Safety
/// Both must be strings that end with a zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ape_say(what: *const c_char, text: *const c_char, a: i32, b: i32, c: i32, d: i32) {
    // SAFETY: the caller promises it.
    let (what, text) = unsafe { (read(what), read(text)) };
    if let Some(message) = Message::from_system(&what, text, [a, b, c, d]) {
        say(message);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn ape_touch(id: u64, phase: i32, x: f32, y: f32) {
    let phase = [TouchPhase::Start, TouchPhase::Move, TouchPhase::End, TouchPhase::Cancel][phase.clamp(0, 3) as usize];
    say(Message::Touch(Touch { id, phase, at: pos2(x, y) / zoom() }));
}

#[unsafe(no_mangle)]
pub extern "C" fn ape_edges(left: f32, top: f32, right: f32, bottom: f32, keyboard: bool) {
    let [left, right, top, bottom] = [left, right, top, bottom].map(|v| v / zoom());
    say(Message::Edges { left, right, top, bottom, keyboard });
}

/// Call before `ape_start` for folders that are somewhere else than the last time.
///
/// # Safety
/// Both must be strings that end with a zero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ape_moved(old: *const c_char, new: *const c_char) {
    // SAFETY: the caller promises it.
    let (old, new) = unsafe { (read(old), read(new)) };
    if let Err(e) = ape_app::settings::vaults_moved(Path::new(&old), Path::new(&new)) {
        eprintln!("ape: could not follow {old}: {e}");
    }
}

/// Says where everything is kept. Call this first.
///
/// # Safety
/// Both must be strings that end with a zero, and no other thread may run yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ape_folders(support: *const c_char, caches: *const c_char) {
    // SAFETY: the caller promises it.
    let (support, caches) = unsafe { (read(support), read(caches)) };
    for (name, folder) in [("HOME", Path::new(&support).to_owned()), ("XDG_CONFIG_HOME", Path::new(&support).join("config")), ("XDG_DATA_HOME", Path::new(&support).join("data")), ("XDG_CACHE_HOME", caches.into())] {
        // SAFETY: nothing else runs yet that reads the environment.
        unsafe { std::env::set_var(name, folder) };
    }
}

/// Runs the app, with its vaults in `documents`. Does not return.
///
/// # Safety
/// `documents` must be a string that ends with a zero, and this must be the main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ape_start(documents: *const c_char) {
    // SAFETY: the caller promises it.
    let documents = PathBuf::from(unsafe { read(documents) });
    let (sender, inbox): (Sender<Message>, Receiver<Message>) = channel();
    let mut options = eframe::NativeOptions::default();
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        // The usual limits are more than old iPhones and the simulator have, and than this needs.
        setup.device_descriptor = Arc::new(|adapter| wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits { max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d, ..wgpu::Limits::downlevel_webgl2_defaults() },
            ..Default::default()
        });
    }
    let result = eframe::run_native(
        "ape",
        options,
        Box::new(move |cc| {
            if let Ok(handle) = cc.window_handle()
                && let RawWindowHandle::UiKit(h) = handle.as_raw()
            {
                // SAFETY: the view is there, and this is the main thread, where windows are made.
                unsafe { ape_view(h.ui_view.as_ptr()) };
            }
            let settings = ape_app::settings::folder();
            // The vault used last, if it is still there.
            let last = settings.as_ref().and_then(|f| std::fs::read(f.join("last-vault")).ok()).map(|p| PathBuf::from(OsStr::from_bytes(&p))).filter(|p| p.is_dir());
            let mut app = App::new(&cc.egui_ctx, last, settings.map(|f| f.join("settings.json")));
            app.on_phone(&cc.egui_ctx, Phone::new(documents, inbox, hear));
            let mut place = SAY.lock().unwrap();
            EARLY.lock().unwrap().drain(..).for_each(|m| _ = sender.send(m));
            *place = Some((sender, cc.egui_ctx.clone()));
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = result {
        eprintln!("ape: could not start: {e}");
    }
}

fn hear(ask: Ask) {
    trace(|| format!("< {ask:?}"));
    let (what, text, n) = ask.to_system();
    // A zero in the text would be its end for Swift.
    let Ok(what) = CString::new(what) else { return };
    let text = CString::new(text.replace('\0', "\u{fffd}")).unwrap_or_default();
    // SAFETY: both are strings, which Swift copies before it returns.
    unsafe { ape_hear(what.as_ptr(), text.as_ptr(), n[0], n[1], n[2], n[3]) };
}
