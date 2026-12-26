//! `jtp-gui`: the desktop front end of just-texture-packer.

pub mod app;
pub mod ffi;
pub mod form;
pub mod layout;
pub mod model;
pub mod preview;
pub mod tree;

use std::ffi::OsString;
use std::os::raw::c_char;

use raven::{R_BACKEND_DEFAULT, RInitDesc};

pub use app::{App, Options, Session, inspect};

pub const APP_ID: &str = "io.github.damirlut.just-texture-packer";

/// Raven's diagnostics go to stderr; one means a widget or an XML attribute was refused.
unsafe extern "C" fn report_raven_error(
    code: raven::RError,
    severity: raven::RSeverity,
    detail: *const c_char,
) {
    let code = unsafe { raven::text(raven::Rerror_to_string(code)) };
    let severity = unsafe { raven::text(raven::Rseverity_to_string(severity)) };
    let detail = unsafe { raven::text(detail) };
    eprintln!("[raven] {severity} {code}: {detail}");
}

/// Starts Raven, runs the GUI and returns the process exit code.
pub fn run(args: Vec<OsString>) -> i32 {
    let options = match Options::parse(args) {
        Ok(options) => options,
        Err(code) => return code,
    };
    if options.snapshot.is_some() {
        // Nothing else runs in the process by now.
        unsafe { isolate_state("jtp-gui-snapshot") };
    }
    if !start("jtp-gui") {
        eprintln!("jtp-gui: cannot start the GUI (no display or graphics device)");
        return 1;
    }
    let code = match App::open(options) {
        Some(session) => session.run(),
        None => {
            eprintln!("jtp-gui: the window layout was refused");
            1
        }
    };
    unsafe { raven::Rshutdown() };
    code
}

/// Starts Raven. `false` when there is no display or no graphics device.
pub fn start(app_name: &str) -> bool {
    let app_id = raven::cstr(APP_ID);
    unsafe { raven::Rapp_set_id(app_id.as_ptr()) };
    let mut desc: RInitDesc = unsafe { std::mem::zeroed() };
    let app_name = raven::cstr(app_name);
    desc.app_name = app_name.as_ptr();
    desc.backend = R_BACKEND_DEFAULT;
    unsafe { raven::Rerror_set_callback(Some(report_raven_error)) };
    let started = unsafe { raven::Rinit_ex(&desc) };
    started != 0
}

/// A run that is not the user's own starts with no window state, and keeps what it
/// remembers in a folder of its own.
///
/// # Safety
/// Before Raven starts its threads: nothing else reads the environment by then.
pub unsafe fn isolate_state(folder: &str) {
    let dir = std::env::temp_dir().join(folder);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    unsafe { std::env::set_var("RAVEN_STATE_DIR", dir) };
}
