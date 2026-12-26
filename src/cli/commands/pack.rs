use std::path::PathBuf;

use super::super::args::{CliFlags, FlagValue, ParsedCli};
use super::super::ui::console::ConsoleLogger;
use super::super::ui::summary::print_report;
use crate::config::load::{CliOverrides, load_config};
use crate::core::errors::JtpError;
use crate::core::logger::Logger;
use crate::core::pipeline::{PipelineOptions, RunFlags, run_pipeline};
use crate::utils::paths::resolve;

pub fn pack_command(parsed: &ParsedCli, logger: &ConsoleLogger) -> Result<(), JtpError> {
    let flags = &parsed.flags;
    let root_dir = resolve(std::path::Path::new(
        parsed.positionals.first().map_or(".", String::as_str),
    ));

    let loaded = load_config(&root_dir, &overrides(flags))?;
    let mut config = loaded.config;
    // `--jobs` skips validation, like it always did: anything below one worker means one.
    if let Some(jobs) = &flags.concurrency {
        let workers = match jobs {
            FlagValue::Number(value) => value.trunc().max(1.0) as u32,
            _ => 1,
        };
        config.concurrency = workers;
    }

    let report = run_pipeline(
        PipelineOptions {
            root_dir,
            base_dir: loaded.base_dir,
            config,
            config_path: loaded.config_path,
        },
        RunFlags {
            dry_run: flags.dry_run,
            check: flags.check,
            clean: flags.clean,
        },
        logger,
    )?;

    print_report(
        &report,
        logger,
        &std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    );
    if flags.json {
        logger.output(&crate::utils::hash::pretty_json(&report.to_json()));
    }

    if let Some(check) = &report.check
        && !check.ok
    {
        return Err(JtpError::check_failed(
            format!(
                "Generated files are stale ({} difference(s))",
                check.differences.len()
            ),
            "Run `jtp pack` to regenerate them.",
        ));
    }
    Ok(())
}

fn overrides(flags: &CliFlags) -> CliOverrides {
    CliOverrides {
        config: flags.config.clone(),
        out: flags.out.clone(),
        name: flags.name.clone(),
        formats: flags.formats.clone(),
        max_width: flags.max_width.clone(),
        max_height: flags.max_height.clone(),
        padding: flags.padding.clone(),
        extrude: flags.extrude.clone(),
        crop: flags.crop,
        animations: flags.animations,
    }
}
