//! Starts the app on Android, and passes messages between it and `Main.java`.

#![cfg(target_os = "android")]

use eframe::egui::{self, Key, Modifiers, TouchPhase, pos2};
use jni::objects::{Global, JClass, JObject, JString, JValue};
use jni::sys::jint;
use jni::{EnvUnowned, JavaVM, jni_sig, jni_str};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use vellum_app::touch::Touch;
use vellum_app::ui::{App, Ask, Edit, Message, Phone};
use winit::platform::android::activity::AndroidApp;

/// What Java says goes in here, also before the app runs and while it starts anew.
static SAY: Mutex<Option<(Sender<Message>, egui::Context, AndroidApp)>> = Mutex::new(None);
static EARLY: Mutex<Vec<Said>> = Mutex::new(Vec::new());

struct Said {
    what: String,
    text: String,
    n: [i32; 5],
}

/// Both sides have one function that hears what the other one says.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_vellum_Main_say<'a>(mut env: EnvUnowned<'a>, _: JClass<'a>, what: JString<'a>, text: JString<'a>, a: jint, b: jint, c: jint, d: jint, e: jint) {
    let said = env.with_env(|env| -> jni::errors::Result<Said> { Ok(Said { what: what.try_to_string(env)?, text: text.try_to_string(env)?, n: [a, b, c, d, e] }) });
    if let jni::Outcome::Ok(said) = said.into_outcome() {
        let state = SAY.lock().unwrap();
        match &*state {
            Some(s) => pass(s, said),
            None => EARLY.lock().unwrap().push(said),
        }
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
        "edit" => Message::Edit(Edit { before: n[0], after: n[1], text: said.text, select: (n[2], n[3]) }),
        "key" => {
            let Some(key) = Key::from_name(&said.text) else { return };
            let held = |bit: i32| n[0] & bit != 0;
            Message::Key(key, Modifiers { shift: held(1), ctrl: held(2), command: held(2), alt: held(4), mac_cmd: false })
        }
        "back" => Message::Back,
        "paste" => Message::Paste(said.text),
        "copy" => Message::Copy,
        "cut" => Message::Cut,
        "link" => Message::Link(said.text),
        "share" => Message::Share(said.text),
        "file" => Message::ShareFile(PathBuf::from(said.text)),
        "dark" => Message::Dark(n[0] != 0),
        "access" => Message::Access(n[0] != 0),
        "pause" => Message::Pause,
        "resume" => Message::Resume,
        _ => return,
    };
    let _ = say.send(message);
    ctx.request_repaint();
}

fn hear(vm: &JavaVM, activity: &Global<JObject<'static>>, ask: Ask) {
    let yes = i32::from;
    let (what, text, n) = match ask {
        Ask::Field(f) => ("field", f.text, [f.from as i32, f.to as i32, yes(f.secret) | yes(f.lines) << 1, f.edits as i32]),
        Ask::Keyboard(on) => ("keyboard", String::new(), [yes(on), 0, 0, 0]),
        Ask::Copy(text) => ("copy", text, [0; 4]),
        Ask::Paste => ("paste", String::new(), [0; 4]),
        Ask::Open(url) => ("open", url, [0; 4]),
        Ask::OpenFile(path) => ("file", path.to_string_lossy().into_owned(), [0; 4]),
        Ask::Dark(on) => ("dark", String::new(), [yes(on), 0, 0, 0]),
        Ask::Leave => ("leave", String::new(), [0; 4]),
        Ask::Access => ("access", String::new(), [0; 4]),
        Ask::Held => ("held", String::new(), [0; 4]),
    };
    let result = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        let (what, text) = (env.new_string(what)?, env.new_string(&text)?);
        let args = [JValue::Object(&what), JValue::Object(&text), n[0].into(), n[1].into(), n[2].into(), n[3].into()];
        env.call_method(activity.as_obj(), jni_str!("hear"), jni_sig!("(Ljava/lang/String;Ljava/lang/String;IIII)V"), &args)?;
        Ok(())
    });
    if let Err(e) = result {
        eprintln!("vellum: Android did not hear {what:?}: {e}");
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
    let options = eframe::NativeOptions { android_app: Some(android.clone()), ..Default::default() };
    let result = eframe::run_native(
        "vellum",
        options,
        Box::new(move |cc| {
            let settings = vellum_app::settings::folder();
            // The vault used last, if it is still there.
            let last = settings.as_ref().and_then(|f| std::fs::read_to_string(f.join("last-vault")).ok()).map(PathBuf::from).filter(|p| p.is_dir());
            let mut app = App::new(&cc.egui_ctx, last, settings.map(|f| f.join("settings.json")));
            app.on_phone(&cc.egui_ctx, Phone::new(files.join("vaults"), inbox, move |ask| hear(&vm, &activity, ask)));
            let state = (say, cc.egui_ctx.clone(), android.clone());
            let mut place = SAY.lock().unwrap();
            EARLY.lock().unwrap().drain(..).for_each(|said| pass(&state, said));
            *place = Some(state);
            Ok(Box::new(app))
        }),
    );
    *SAY.lock().unwrap() = None;
    if let Err(e) = result {
        eprintln!("vellum: could not start: {e}");
    }
}
