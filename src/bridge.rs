use serde_json::{Value, json};
use std::{
    ffi::{CStr, CString, c_char},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use tokio::sync::mpsc;

pub enum Input {
    Message(String),
    Tray(bool),
    Dialog {
        id: u64,
        status: i32,
        path: Option<PathBuf>,
    },
}

#[repr(u32)]
#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Message,
    Folder,
    Executable,
    Notify,
    TestPass,
    TestFail,
}

unsafe extern "C" {
    fn cu_shell_main(html: *const c_char, profile: *const u16, smoke: i32) -> i32;
    fn cu_host_emit(action: u32, id: u64, json: *const c_char);
}
static QUEUE: OnceLock<mpsc::Sender<Input>> = OnceLock::new();

pub fn run(dir: &Path, tx: mpsc::Sender<Input>, smoke: bool) -> i32 {
    let html =
        CString::new(include_str!(concat!(env!("OUT_DIR"), "/index.html"))).expect("embedded page");
    let profile: Vec<u16> = dir
        .join(if smoke { "SmokeWebView2" } else { "WebView2" })
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    if QUEUE.set(tx).is_err() {
        return 2;
    }
    // SAFETY: both buffers outlive the synchronous UI loop on the main thread.
    unsafe { cu_shell_main(html.as_ptr(), profile.as_ptr(), smoke.into()) }
}

fn enqueue(input: Input) -> bool {
    QUEUE.get().is_some_and(|tx| tx.try_send(input).is_ok())
}

// SAFETY: only the native shell calls these symbols, with borrowed NUL-terminated UTF-8.
#[unsafe(no_mangle)]
unsafe extern "C" fn cu_core_dispatch(s: *const c_char) -> i32 {
    std::panic::catch_unwind(|| {
        if s.is_null() {
            return 0;
        }
        let bytes = unsafe { CStr::from_ptr(s) }.to_bytes();
        if bytes.len() > 16384 {
            return 0;
        }
        std::str::from_utf8(bytes)
            .is_ok_and(|v| enqueue(Input::Message(v.to_owned())))
            .into()
    })
    .unwrap_or(0)
}
#[unsafe(no_mangle)]
extern "C" fn cu_core_tray(available: i32) {
    let _ = std::panic::catch_unwind(|| enqueue(Input::Tray(available != 0)));
}
#[unsafe(no_mangle)]
unsafe extern "C" fn cu_core_dialog(id: u64, status: i32, s: *const c_char) {
    let _ = std::panic::catch_unwind(|| {
        let path = if s.is_null() {
            None
        } else {
            unsafe { CStr::from_ptr(s) }
                .to_str()
                .ok()
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
        };
        enqueue(Input::Dialog { id, status, path })
    });
}

pub fn action(a: Action, id: u64) {
    // SAFETY: no pointer is required for a fixed native action.
    unsafe { cu_host_emit(a as u32, id, std::ptr::null()) }
}
pub fn emit(v: Value) {
    if let Ok(text) = CString::new(v.to_string()) {
        // SAFETY: the host copies the data before returning.
        unsafe { cu_host_emit(Action::Message as u32, 0, text.as_ptr()) }
    }
}
pub fn event(name: &str, data: Value) {
    emit(json!({"v":1,"type":"event","event":name,"data":data}));
}
