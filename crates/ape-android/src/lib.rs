//! Starts the app on Android, and passes messages between it and `Main.java`.

#![cfg(target_os = "android")]

use eframe::egui::{self, TouchPhase, pos2};
use eframe::{EframeWinitApplication, UserEvent};
use jni::objects::{Global, JClass, JObject, JString, JValue};
use jni::sys::jint;
use jni::{EnvUnowned, JavaVM, jni_sig, jni_str};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use ape_app::touch::Touch;
use ape_app::ui::{App, Ask, Message, Phone};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::android::EventLoopBuilderExtAndroid;
use winit::platform::android::activity::AndroidApp;
use winit::window::WindowId;

/// What Java says goes in here, also before the app runs and while it starts anew.
static SAY: Mutex<Option<(Sender<Message>, egui::Context, AndroidApp)>> = Mutex::new(None);
static EARLY: Mutex<Vec<Said>> = Mutex::new(Vec::new());

/// Whether the app is in the background, where nothing is drawn.
static AWAY: AtomicBool = AtomicBool::new(false);
/// How often the app was left, and up to which of these times it has saved everything.
static LEFT: Mutex<(u64, u64)> = Mutex::new((0, 0));
static SAVED: Condvar = Condvar::new();
/// How long Android waits for that. It says that an app does not answer after five seconds.
const PATIENCE: Duration = Duration::from_millis(1500);

struct Said {
    what: String,
    text: String,
    n: [i32; 5],
}

/// Both sides have one function that hears what the other one says.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_lumberj3ck_ape_Main_say<'a>(mut env: EnvUnowned<'a>, _: JClass<'a>, what: JString<'a>, text: JString<'a>, a: jint, b: jint, c: jint, d: jint, e: jint) {
    let said = env.with_env(|env| -> jni::errors::Result<Said> { Ok(Said { what: what.try_to_string(env)?, text: text.try_to_string(env)?, n: [a, b, c, d, e] }) });
    if let jni::Outcome::Ok(said) = said.into_outcome() {
        let leaves = said.what == "pause";
        if said.what == "resume" {
            AWAY.store(false, Ordering::Relaxed);
        }
        let ctx = {
            let state = SAY.lock().unwrap();
            match &*state {
                Some(s) => {
                    pass(s, said);
                    leaves.then(|| s.1.clone())
                }
                None => {
                    EARLY.lock().unwrap().push(said);
                    None
                }
            }
        };
        if let Some(ctx) = ctx {
            wait_until_saved(&ctx);
        }
        if leaves {
            AWAY.store(true, Ordering::Relaxed);
        }
    }
}

/// Messages are handled while drawing, and that ends as soon as Android has left the app. It may
/// end the whole process after that, so it has to wait for the app to save first.
fn wait_until_saved(ctx: &egui::Context) {
    let mut left = LEFT.lock().unwrap();
    left.0 += 1;
    let this = left.0;
    ctx.request_repaint();
    let (_left, late) = SAVED.wait_timeout_while(left, PATIENCE, |l| l.1 < this).unwrap();
    if late.timed_out() {
        eprintln!("ape: left before everything was saved");
    }
}

/// The app, which also tells when it has saved everything after it was left.
struct Watched {
    app: App,
    left: u64,
}

impl eframe::App for Watched {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
        let mut left = LEFT.lock().unwrap();
        if left.1 < self.left && !self.app.is_leaving() {
            left.1 = self.left;
            SAVED.notify_all();
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.left = LEFT.lock().unwrap().0;
        self.app.raw_input_hook(ctx, raw);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        self.app.clear_color(visuals)
    }
}

/// Lets the thread sleep in the background. A frame that is due then is never drawn, and the
/// toolkit would ask for it over and over again, without a pause.
struct Restful<'a>(EframeWinitApplication<'a>);

impl ApplicationHandler<UserEvent> for Restful<'_> {
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.0.about_to_wait(event_loop);
        if AWAY.load(Ordering::Relaxed) {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.0.resumed(event_loop);
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.0.suspended(event_loop);
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        self.0.new_events(event_loop, cause);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        self.0.user_event(event_loop, event);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, window: WindowId, event: WindowEvent) {
        self.0.window_event(event_loop, window, event);
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, device: DeviceId, event: DeviceEvent) {
        self.0.device_event(event_loop, device, event);
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        self.0.memory_warning(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.0.exiting(event_loop);
    }
}

fn pass((say, ctx, android): &(Sender<Message>, egui::Context, AndroidApp), said: Said) {
    let n = said.n;
    // It can be changed in the settings of the phone while the app runs.
    let scale = android.config().density().map_or(1.0, |d| d as f32 / 160.0);
    let points = |pixels: i32| pixels as f32 / scale;
    let message = match said.what.as_str() {
        "touch" => {
            let phase = [TouchPhase::Start, TouchPhase::Move, TouchPhase::End, TouchPhase::Cancel][n[1].clamp(0, 3) as usize];
            Message::Touch(Touch { id: n[0] as u64, phase, at: pos2(points(n[2]), points(n[3])) })
        }
        "edges" => Message::Edges { left: points(n[0]), top: points(n[1]), right: points(n[2]), bottom: points(n[3]), keyboard: n[4] != 0 },
        what => match Message::from_system(what, said.text, [n[0], n[1], n[2], n[3]]) {
            Some(message) => message,
            None => return,
        },
    };
    let _ = say.send(message);
    ctx.request_repaint();
}

fn hear(vm: &JavaVM, activity: &Global<JObject<'static>>, ask: Ask) {
    let (what, text, n) = ask.to_system();
    let result = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let (what, text) = (env.new_string(what)?, env.new_string(&text)?);
        let args = [JValue::Object(&what), JValue::Object(&text), n[0].into(), n[1].into(), n[2].into(), n[3].into()];
        env.call_method(activity.as_obj(), jni_str!("hear"), jni_sig!("(Ljava/lang/String;Ljava/lang/String;IIII)V"), &args)?;
        Ok(())
    });
    if let Err(e) = result {
        eprintln!("ape: Android did not hear {what:?}: {e}");
    }
}

#[unsafe(no_mangle)]
fn android_main(android: AndroidApp) {
    let Some(files): Option<PathBuf> = android.internal_data_path() else { return };
    // Where the rest of the app looks for the places of settings and the like.
    for (name, folder) in [("HOME", ""), ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")] {
        // SAFETY: nothing else runs in this process yet that reads the environment.
        unsafe { std::env::set_var(name, files.join(folder)) };
    }
    // SAFETY: Android guarantees both pointers for as long as the activity is there.
    let vm = unsafe { JavaVM::from_raw(android.vm_as_ptr().cast()) };
    let activity = vm.attach_current_thread(|env| {
        // SAFETY: as above.
        let object = unsafe { JObject::from_raw(env, android.activity_as_ptr().cast()) };
        let global = env.new_global_ref(&object);
        // It belongs to the activity rather than to this function.
        let _ = object.into_raw();
        global
    });
    let Ok(activity) = activity else { return };
    let (say, inbox): (Sender<Message>, Receiver<Message>) = channel();
    let event_loop = match EventLoop::<UserEvent>::with_user_event().with_android_app(android.clone()).build() {
        Ok(event_loop) => event_loop,
        Err(e) => return eprintln!("ape: could not start: {e}"),
    };
    let app = eframe::create_native(
        "ape",
        eframe::NativeOptions::default(),
        Box::new(move |cc| {
            let settings = ape_app::settings::folder();
            // The vault used last, if it is still there.
            let last = settings.as_ref().and_then(|f| std::fs::read_to_string(f.join("last-vault")).ok()).map(PathBuf::from).filter(|p| p.is_dir());
            let mut app = App::new(&cc.egui_ctx, last, settings.map(|f| f.join("settings.json")));
            app.on_phone(&cc.egui_ctx, Phone::new(files.join("vaults"), inbox, move |ask| hear(&vm, &activity, ask)));
            let state = (say, cc.egui_ctx.clone(), android.clone());
            let mut place = SAY.lock().unwrap();
            EARLY.lock().unwrap().drain(..).for_each(|said| pass(&state, said));
            *place = Some(state);
            Ok(Box::new(Watched { app, left: 0 }))
        }),
        &event_loop,
    );
    let result = event_loop.run_app(&mut Restful(app));
    *SAY.lock().unwrap() = None;
    if let Err(e) = result {
        eprintln!("ape: could not start: {e}");
    }
}
