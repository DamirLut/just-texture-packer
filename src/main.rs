use std::io::Write;
use std::sync::atomic::Ordering;

use just_texture_packer::cli::run::{VERBOSE, run_cli};
use just_texture_packer::cli::ui::console::ConsoleLogger;

fn main() {
    // A panic is a bug in the packer; it still leaves through the regular error report.
    std::panic::set_hook(Box::new(|info| {
        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(stderr, "error {info}");
        if VERBOSE.load(Ordering::Relaxed)
            && let Some(location) = info.location()
        {
            let _ = writeln!(stderr, "\x1b[2m• at {location}\x1b[0m");
        }
        std::process::exit(1);
    }));

    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    std::process::exit(run_cli(&argv, &mut ConsoleLogger::stdio()));
}
