//! Write Vellum add-ons in Rust. See `addons/overview` for a whole one.
//!
//! ```ignore
//! vellum_addon::addon!(run);
//! fn run(input: &Value) -> Result<Value, String> { … }
//! ```
//!
//! The input is `{"command", "note": {"path", "text", "selection": [start, end]}}` for a
//! command (without `note` when none is open), or `{"block", "text"}` for a code block.
//! Places in a text are counted in bytes.
//!
//! The answer to a command can have `insert` (text that replaces the selection, or `range`),
//! `notice`, or `create: {"path", "text"}` with the permission `write`. A block is answered
//! with `markdown`. An `Err` is shown to the user.

pub use serde_json::{Value, json};

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "vellum")]
unsafe extern "C" {
    #[link_name = "call"]
    fn host_call(at: *const u8, len: usize) -> i64;
}

/// Asks Vellum something. This needs the permission `read`.
#[cfg(target_arch = "wasm32")]
fn ask(question: Value) -> Result<Value, String> {
    let question = question.to_string();
    let answer = unsafe { host_call(question.as_ptr(), question.len()) };
    // Vellum put the answer in memory that it got from `alloc`.
    let answer = unsafe { take((answer >> 32) as u32 as *mut u8, answer as u32 as usize) };
    let answer: Value = serde_json::from_slice(&answer).map_err(|e| e.to_string())?;
    match answer["error"].as_str() {
        Some(e) => Err(e.to_owned()),
        None => Ok(answer),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn ask(_: Value) -> Result<Value, String> {
    Err("only Vellum can answer this".into())
}

/// All notes, each as `{"path", "tags", "tasksOpen", "tasksDone"}`.
pub fn notes() -> Result<Vec<Value>, String> {
    match ask(json!({ "notes": true }))? {
        Value::Array(notes) => Ok(notes),
        _ => Err("expected a list of notes".into()),
    }
}

/// The text of a note, by its path in the vault.
pub fn read(path: &str) -> Result<String, String> {
    Ok(ask(json!({ "read": path }))?["text"].as_str().unwrap_or_default().to_owned())
}

#[doc(hidden)]
pub fn alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// # Safety
/// `at` and `len` have to be from one call of `alloc`, and are used up.
#[doc(hidden)]
pub unsafe fn take(at: *mut u8, len: usize) -> Box<[u8]> {
    unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(at, len)) }
}

#[doc(hidden)]
pub fn answer(input: &[u8], run: fn(&Value) -> Result<Value, String>) -> i64 {
    let answer = serde_json::from_slice(input).map_err(|e| e.to_string()).and_then(|v| run(&v)).unwrap_or_else(|e| json!({ "error": e }));
    let bytes = answer.to_string().into_bytes().into_boxed_slice();
    let len = bytes.len();
    ((Box::into_raw(bytes).cast::<u8>() as usize as i64) << 32) | len as i64
}

/// Makes `fn(&Value) -> Result<Value, String>` what Vellum runs.
#[macro_export]
macro_rules! addon {
    ($run:path) => {
        // Elsewhere, such as in tests, these names would clash with others.
        #[cfg_attr(target_arch = "wasm32", unsafe(export_name = "alloc"))]
        pub extern "C" fn __vellum_alloc(len: usize) -> *mut u8 {
            $crate::alloc(len)
        }

        /// # Safety
        /// The input has to be in memory from `__vellum_alloc`, and is used up.
        #[cfg_attr(target_arch = "wasm32", unsafe(export_name = "run"))]
        pub unsafe extern "C" fn __vellum_run(at: *mut u8, len: usize) -> i64 {
            let input = unsafe { $crate::take(at, len) };
            $crate::answer(&input, $run)
        }
    };
}
