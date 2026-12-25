//! The few GTK and WebKit functions the host needs, loaded when it starts, so that
//! building needs no development packages and the main app never depends on them.

use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

type Ptr = *mut c_void;

macro_rules! api {
    ($($lib:literal { $($name:ident($($arg:ty),*) $(-> $ret:ty)?;)* })*) => {
        #[allow(non_snake_case)]
        struct Api { $($($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*)* }
        impl Api {
            fn load() -> Result<Api, String> {
                // SAFETY: these are the system's own libraries, the signatures follow their
                // documentation, and leaking each library keeps its functions valid forever.
                unsafe {
                    $(let lib = Box::leak(Box::new(Library::new($lib).map_err(|e| format!("{} is not available: {e}", $lib))?));
                    $(let $name = *lib.get(concat!(stringify!($name), "\0").as_bytes()).map_err(|e| e.to_string())?;)*)*
                    Ok(Api { $($($name,)*)* })
                }
            }
        }
    };
}

api! {
    "libglib-2.0.so.0" {
        g_idle_add(unsafe extern "C" fn(Ptr) -> c_int, Ptr) -> c_uint;
        g_error_free(Ptr);
        g_dgettext(*const c_char, *const c_char) -> *const c_char;
        g_bytes_new(*const c_void, usize) -> Ptr;
        g_bytes_unref(Ptr);
    }
    "libgobject-2.0.so.0" {
        g_object_ref(Ptr) -> Ptr;
        g_object_unref(Ptr);
        g_signal_connect_data(Ptr, *const c_char, *const c_void, Ptr, *const c_void, c_int) -> u64;
    }
    "libgio-2.0.so.0" {
        g_memory_input_stream_new_from_bytes(Ptr) -> Ptr;
        g_input_stream_read(Ptr, Ptr, usize, Ptr, *mut Ptr) -> isize;
        g_file_new_for_path(*const c_char) -> Ptr;
        g_file_trash(Ptr, Ptr, *mut Ptr) -> c_int;
    }
    "libsoup-3.0.so.0" {
        soup_message_headers_get_one(Ptr, *const c_char) -> *const c_char;
    }
    "libgtk-3.so.0" {
        gtk_init_check(*mut c_int, *mut Ptr) -> c_int;
        gtk_window_new(c_int) -> Ptr;
        gtk_window_set_title(Ptr, *const c_char);
        gtk_window_set_default_size(Ptr, c_int, c_int);
        gtk_window_present(Ptr);
        gtk_container_add(Ptr, Ptr);
        gtk_widget_show_all(Ptr);
        gtk_main();
        gtk_main_quit();
        gtk_page_setup_new() -> Ptr;
        gtk_page_setup_set_paper_size(Ptr, Ptr);
        gtk_page_setup_set_top_margin(Ptr, f64, c_int);
        gtk_page_setup_set_bottom_margin(Ptr, f64, c_int);
        gtk_page_setup_set_left_margin(Ptr, f64, c_int);
        gtk_page_setup_set_right_margin(Ptr, f64, c_int);
        gtk_paper_size_new(*const c_char) -> Ptr;
        gtk_paper_size_free(Ptr);
        gtk_print_settings_new() -> Ptr;
        gtk_print_settings_set(Ptr, *const c_char, *const c_char);
        gtk_print_settings_set_printer(Ptr, *const c_char);
    }
    "libwebkit2gtk-4.1.so.0" {
        webkit_website_data_manager_new(*const c_char, *const c_char, *const c_char, *const c_char, *const c_char) -> Ptr;
        webkit_web_context_new_with_website_data_manager(Ptr) -> Ptr;
        webkit_web_context_register_uri_scheme(Ptr, *const c_char, unsafe extern "C" fn(Ptr, Ptr), Ptr, *const c_void);
        webkit_web_context_get_security_manager(Ptr) -> Ptr;
        webkit_security_manager_register_uri_scheme_as_secure(Ptr, *const c_char);
        webkit_web_view_new_with_context(Ptr) -> Ptr;
        webkit_web_view_get_settings(Ptr) -> Ptr;
        webkit_web_view_load_uri(Ptr, *const c_char);
        webkit_web_view_evaluate_javascript(Ptr, *const c_char, isize, *const c_char, *const c_char, Ptr, *const c_void, Ptr);
        webkit_print_operation_new(Ptr) -> Ptr;
        webkit_print_operation_set_print_settings(Ptr, Ptr);
        webkit_print_operation_set_page_setup(Ptr, Ptr);
        webkit_print_operation_print(Ptr);
        webkit_settings_set_javascript_can_access_clipboard(Ptr, c_int);
        webkit_settings_set_enable_developer_extras(Ptr, c_int);
        webkit_settings_set_enable_write_console_messages_to_stdout(Ptr, c_int);
        webkit_uri_scheme_request_get_uri(Ptr) -> *const c_char;
        webkit_uri_scheme_request_get_http_method(Ptr) -> *const c_char;
        webkit_uri_scheme_request_get_http_headers(Ptr) -> Ptr;
        webkit_uri_scheme_request_get_http_body(Ptr) -> Ptr;
        webkit_uri_scheme_request_finish_with_response(Ptr, Ptr);
        webkit_uri_scheme_response_new(Ptr, i64) -> Ptr;
        webkit_uri_scheme_response_set_status(Ptr, c_uint, *const c_char);
        webkit_uri_scheme_response_set_content_type(Ptr, *const c_char);
    }
}

static API: OnceLock<Api> = OnceLock::new();

fn api() -> &'static Api {
    API.get().expect("webkit::start loads the libraries first")
}

fn cstring(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap()
}

/// # Safety
/// `s` must be null or a valid C string.
unsafe fn owned(s: *const c_char) -> String {
    if s.is_null() { String::new() } else { unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned() }
}

pub struct Request {
    pub method: String,
    pub uri: String,
    pub token: String,
    pub body: Vec<u8>,
}

pub struct Response {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

/// Answers page requests, each on a thread of its own.
pub type Handler = fn(Request) -> Response;

pub struct Options<'a> {
    pub title: &'a str,
    pub url: &'a str,
    /// Where the page's local storage and caches are kept.
    pub data_dir: &'a str,
    pub cache_dir: &'a str,
    pub debug: bool,
    pub handler: Handler,
}

/// Shows the window and returns when it is closed. Must run on the main thread.
pub fn run(o: &Options) -> Result<(), String> {
    let g = API.get_or_init(|| match Api::load() {
        Ok(api) => api,
        Err(e) => {
            eprintln!("vellum-plugins: plugins need WebKitGTK 4.1 and GTK 3: {e}");
            std::process::exit(1);
        }
    });
    // SAFETY: standard GTK start-up on the main thread; every pointer comes from the call before.
    unsafe {
        if (g.gtk_init_check)(null_mut(), null_mut()) == 0 {
            return Err("there is no display to open a window on".into());
        }
        let (data, cache) = (cstring(o.data_dir), cstring(o.cache_dir));
        let manager = (g.webkit_website_data_manager_new)(
            c"base-data-directory".as_ptr(), data.as_ptr(), c"base-cache-directory".as_ptr(), cache.as_ptr(), null(),
        );
        let context = (g.webkit_web_context_new_with_website_data_manager)(manager);
        let security = (g.webkit_web_context_get_security_manager)(context);
        (g.webkit_security_manager_register_uri_scheme_as_secure)(security, c"vellum".as_ptr());
        (g.webkit_web_context_register_uri_scheme)(context, c"vellum".as_ptr(), on_request, o.handler as Ptr, null());

        let view = (g.webkit_web_view_new_with_context)(context);
        let settings = (g.webkit_web_view_get_settings)(view);
        (g.webkit_settings_set_javascript_can_access_clipboard)(settings, 1);
        (g.webkit_settings_set_enable_developer_extras)(settings, o.debug as c_int);
        (g.webkit_settings_set_enable_write_console_messages_to_stdout)(settings, o.debug as c_int);

        let window = (g.gtk_window_new)(0);
        (g.gtk_window_set_title)(window, cstring(o.title).as_ptr());
        (g.gtk_window_set_default_size)(window, 1200, 800);
        (g.gtk_container_add)(window, view);
        (g.g_signal_connect_data)(window, c"destroy".as_ptr(), g.gtk_main_quit as *const c_void, null_mut(), null(), 0);
        (g.g_signal_connect_data)(window, c"delete-event".as_ptr(), on_close as *const c_void, null_mut(), null(), 0);
        (g.webkit_web_view_load_uri)(view, cstring(o.url).as_ptr());
        WINDOW.set(Window { window, view }).ok();
        (g.gtk_widget_show_all)(window);
        (g.gtk_main)();
    }
    Ok(())
}

struct Window {
    window: Ptr,
    view: Ptr,
}
// SAFETY: the pointers are only used on the main thread, inside `on_main` callbacks.
unsafe impl Send for Window {}
unsafe impl Sync for Window {}
static WINDOW: OnceLock<Window> = OnceLock::new();

/// How long the page may take to save before the window closes anyway.
const LAST_WORDS: Duration = Duration::from_secs(8);
static CLOSING: AtomicBool = AtomicBool::new(false);
static STAYED: AtomicBool = AtomicBool::new(false);
static READY: Mutex<Option<Vec<(String, bool)>>> = Mutex::new(Some(Vec::new()));

unsafe extern "C" fn on_close(_window: Ptr, _event: Ptr, _data: Ptr) -> c_int {
    // Asked a second time, or before there is anything to save: close at once.
    if CLOSING.load(Ordering::SeqCst) || STAYED.load(Ordering::SeqCst) || READY.lock().unwrap().is_some() {
        return 0;
    }
    close();
    1
}

/// Lets the page save, then closes the window.
pub fn close() {
    if READY.lock().unwrap().is_some() {
        return quit();
    }
    CLOSING.store(true, Ordering::SeqCst);
    evaluate("vellumClose()".into(), false);
    std::thread::spawn(|| {
        std::thread::sleep(LAST_WORDS);
        if CLOSING.load(Ordering::SeqCst) {
            quit();
        }
    });
}

/// The page could not save, so its window stays.
pub fn stay() {
    // The next attempt closes it, which is what the page has told the user.
    STAYED.store(true, Ordering::SeqCst);
    CLOSING.store(false, Ordering::SeqCst);
}

/// Runs a script once the page is ready for it, which can be now.
pub fn when_ready(script: String, present: bool) {
    match &mut *READY.lock().unwrap() {
        Some(waiting) => waiting.push((script, present)),
        None => evaluate(script, present),
    }
}

pub fn ready() {
    for (script, present) in READY.lock().unwrap().take().into_iter().flatten() {
        evaluate(script, present);
    }
}

/// Runs a function on the GTK thread.
fn on_main(f: impl FnOnce() + Send + 'static) {
    unsafe extern "C" fn call(data: Ptr) -> c_int {
        // SAFETY: `data` is the box leaked below, and GLib calls this once.
        unsafe { Box::from_raw(data as *mut Box<dyn FnOnce() + Send>)() };
        0
    }
    let boxed: Box<Box<dyn FnOnce() + Send>> = Box::new(Box::new(f));
    // SAFETY: g_idle_add may be called from any thread.
    unsafe { (api().g_idle_add)(call, Box::into_raw(boxed) as Ptr) };
}

/// Runs a script in the page. `present` also brings the window forward.
pub fn evaluate(script: String, present: bool) {
    on_main(move || {
        let Some(w) = WINDOW.get() else { return };
        // SAFETY: on the GTK thread, and the window lives until the process ends.
        unsafe {
            (api().webkit_web_view_evaluate_javascript)(
                w.view, script.as_ptr() as *const c_char, script.len() as isize, null(), null(), null_mut(), null(), null_mut(),
            );
            if present {
                (api().gtk_window_present)(w.window);
            }
        }
    });
}

/// What to do once a file is printed, or could not be.
type Printed = Box<dyn FnOnce(bool) + Send>;

/// Prints the page to a PDF file. `uri` starts with `file://`.
pub fn print(uri: String, done: Printed) {
    unsafe extern "C" fn finished(operation: Ptr, data: Ptr) {
        // SAFETY: WebKit says this once for each operation, always and last. `data` is the box
        // leaked below, and the operation has the reference it was made with.
        unsafe {
            let (done, failed) = *Box::from_raw(data as *mut (Printed, bool));
            (api().g_object_unref)(operation);
            done(!failed);
        }
    }
    unsafe extern "C" fn failed(_operation: Ptr, _error: Ptr, data: Ptr) {
        // SAFETY: comes before `finished`, which releases the box.
        unsafe { (*(data as *mut (Printed, bool))).1 = true };
    }
    on_main(move || {
        let Some(w) = WINDOW.get() else { return done(false) };
        let g = api();
        let data = Box::into_raw(Box::new((done, false))) as Ptr;
        // SAFETY: on the GTK thread; the settings are released once the operation holds them.
        unsafe {
            let settings = (g.gtk_print_settings_new)();
            (g.gtk_print_settings_set)(settings, c"output-file-format".as_ptr(), c"pdf".as_ptr());
            (g.gtk_print_settings_set)(settings, c"output-uri".as_ptr(), cstring(&uri).as_ptr());
            // GTK finds this printer by its name in the user's language.
            (g.gtk_print_settings_set_printer)(settings, (g.g_dgettext)(c"gtk30".as_ptr(), c"Print to File".as_ptr()));
            let operation = (g.webkit_print_operation_new)(w.view);
            (g.webkit_print_operation_set_print_settings)(operation, settings);
            (g.g_object_unref)(settings);
            let page = (g.gtk_page_setup_new)();
            // Null is the usual size of the user's language.
            let paper = (g.gtk_paper_size_new)(paper().map_or(null(), CStr::as_ptr));
            (g.gtk_page_setup_set_paper_size)(page, paper);
            (g.gtk_paper_size_free)(paper);
            const MILLIMETRES: c_int = 3;
            for set in [g.gtk_page_setup_set_top_margin, g.gtk_page_setup_set_bottom_margin, g.gtk_page_setup_set_left_margin, g.gtk_page_setup_set_right_margin] {
                set(page, 18.0, MILLIMETRES);
            }
            (g.webkit_print_operation_set_page_setup)(operation, page);
            (g.g_object_unref)(page);
            (g.g_signal_connect_data)(operation, c"failed".as_ptr(), failed as *const c_void, data, null(), 0);
            (g.g_signal_connect_data)(operation, c"finished".as_ptr(), finished as *const c_void, data, null(), 0);
            (g.webkit_print_operation_print)(operation);
        }
    });
}

/// The paper set for this computer, which GTK does not look at.
fn paper() -> Option<&'static CStr> {
    let name = std::env::var("PAPERSIZE").or_else(|_| std::fs::read_to_string("/etc/papersize")).ok()?;
    let name = name.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?.to_lowercase();
    Some(match name.as_str() {
        "a3" => c"iso_a3",
        "a4" => c"iso_a4",
        "a5" => c"iso_a5",
        "b5" => c"iso_b5",
        "letter" => c"na_letter",
        "legal" => c"na_legal",
        _ => return None,
    })
}

pub fn quit() {
    // SAFETY: on the GTK thread, inside the main loop.
    on_main(|| unsafe { (api().gtk_main_quit)() });
}

pub fn trash(path: &str) -> Result<(), String> {
    let g = api();
    // SAFETY: GIO file functions are thread-safe, and each object is released once.
    unsafe {
        let file = (g.g_file_new_for_path)(cstring(path).as_ptr());
        let mut error = null_mut();
        let ok = (g.g_file_trash)(file, null_mut(), &mut error) != 0;
        (g.g_object_unref)(file);
        if !error.is_null() {
            (g.g_error_free)(error);
        }
        if ok { Ok(()) } else { Err("the desktop has no trash for this folder".into()) }
    }
}

struct Pending(Ptr);
// SAFETY: only passed through worker threads; used on the GTK thread.
unsafe impl Send for Pending {}

unsafe extern "C" fn on_request(request: Ptr, handler: Ptr) {
    let g = api();
    // SAFETY: WebKit passes a live request; the reference taken here is released in `finish`.
    let (r, handler, pending) = unsafe {
        let handler = std::mem::transmute::<Ptr, Handler>(handler);
        let headers = (g.webkit_uri_scheme_request_get_http_headers)(request);
        let token = if headers.is_null() { null() } else { (g.soup_message_headers_get_one)(headers, c"X-Vellum-Token".as_ptr()) };
        // WebKit crashes on reading some kinds of body. Our page never sends those, and
        // anything else has no token.
        let body = if token.is_null() { Vec::new() } else { read_all((g.webkit_uri_scheme_request_get_http_body)(request)) };
        let r = Request {
            method: owned((g.webkit_uri_scheme_request_get_http_method)(request)),
            uri: owned((g.webkit_uri_scheme_request_get_uri)(request)),
            token: owned(token),
            body,
        };
        (r, handler, Pending((g.g_object_ref)(request)))
    };
    std::thread::spawn(move || {
        let response = handler(r);
        on_main(move || {
            let pending = pending;
            finish(pending.0, response);
        });
    });
}

/// Reads and releases a stream. Null means there is no body.
unsafe fn read_all(stream: Ptr) -> Vec<u8> {
    let mut data = Vec::new();
    if stream.is_null() {
        return data;
    }
    let mut chunk = vec![0u8; 64 * 1024];
    // SAFETY: `chunk` outlives each read and its length is passed along.
    unsafe {
        loop {
            let n = (api().g_input_stream_read)(stream, chunk.as_mut_ptr() as Ptr, chunk.len(), null_mut(), null_mut());
            if n <= 0 {
                break;
            }
            data.extend_from_slice(&chunk[..n as usize]);
        }
        (api().g_object_unref)(stream);
    }
    data
}

fn finish(request: Ptr, r: Response) {
    let g = api();
    // SAFETY: on the GTK thread; `g_bytes_new` copies the body, and every object made here,
    // plus the reference from `on_request`, is released once.
    unsafe {
        let bytes = (g.g_bytes_new)(r.body.as_ptr() as *const c_void, r.body.len());
        let stream = (g.g_memory_input_stream_new_from_bytes)(bytes);
        let response = (g.webkit_uri_scheme_response_new)(stream, r.body.len() as i64);
        (g.webkit_uri_scheme_response_set_status)(response, r.status as c_uint, null());
        (g.webkit_uri_scheme_response_set_content_type)(response, cstring(&r.content_type).as_ptr());
        (g.webkit_uri_scheme_request_finish_with_response)(request, response);
        (g.g_object_unref)(response);
        (g.g_object_unref)(stream);
        (g.g_bytes_unref)(bytes);
        (g.g_object_unref)(request);
    }
}
