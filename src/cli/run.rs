use std::sync::atomic::{AtomicBool, Ordering};

use super::args::parse_args;
use super::commands::{init::init_command, pack::pack_command};
use super::help::help_text;
use super::ui::console::ConsoleLogger;
use crate::core::errors::JtpError;
use crate::core::logger::Logger;
use crate::core::pipeline::PACKER_VERSION;

/// Whether the current run asked for `--verbose`; read by the panic hook.
pub static VERBOSE: AtomicBool = AtomicBool::new(false);

/// Runs one CLI invocation and returns the process exit code.
pub fn run_cli(argv: &[String], logger: &mut ConsoleLogger) -> i32 {
    let parsed = match parse_args(argv) {
        Ok(parsed) => parsed,
        Err(error) => return report(&error, logger),
    };
    VERBOSE.store(parsed.flags.verbose, Ordering::Relaxed);
    logger.set_verbosity(parsed.flags.verbose, parsed.flags.quiet);

    let result = match parsed.command.as_str() {
        "pack" => pack_command(&parsed, logger),
        "init" => init_command(&parsed, logger),
        "version" => {
            logger.output(PACKER_VERSION);
            Ok(())
        }
        "help" => {
            logger.output(&help_text(&logger.style));
            Ok(())
        }
        other => {
            logger.error(&format!("unknown command \"{other}\""), None);
            logger.output(&help_text(&logger.style));
            return 1;
        }
    };
    match result {
        Ok(()) => 0,
        Err(error) => report(&error, logger),
    }
}

fn report(error: &JtpError, logger: &ConsoleLogger) -> i32 {
    logger.error(&error.message, error.hint.as_deref());
    error.exit_code()
}
