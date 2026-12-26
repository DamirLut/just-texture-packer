use super::super::args::ParsedCli;
use super::super::ui::console::ConsoleLogger;
use crate::config::schema;
use crate::core::errors::JtpError;
use crate::core::logger::Logger;
use crate::utils::fs::{file_exists, write_file_atomic};
use crate::utils::hash::pretty_json;
use crate::utils::paths::resolve;

/// Writes a starter `packer.config.json` into `<dir>`.
pub fn init_command(parsed: &ParsedCli, logger: &ConsoleLogger) -> Result<(), JtpError> {
    let dir = resolve(std::path::Path::new(
        parsed.positionals.first().map_or(".", String::as_str),
    ));
    let file = dir.join("packer.config.json");

    if !parsed.flags.force && file_exists(&file) {
        return Err(JtpError::config_with_hint(
            format!("Config already exists: {}", file.display()),
            "Use --force to overwrite it.",
        ));
    }

    write_file_atomic(&file, template().as_bytes())?;
    logger.info(&format!("created {}", file.display()));
    Ok(())
}

/// The starter config `jtp init` writes.
fn template() -> String {
    format!("{}\n", pretty_json(&schema::starter_config_value()))
}
