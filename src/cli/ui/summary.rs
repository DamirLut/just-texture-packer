use std::path::Path;

use super::console::ConsoleLogger;
use crate::core::logger::Logger;
use crate::core::pipeline::PackReport;

/// The human-readable report: one block to stderr, then the warnings (which survive `--quiet`).
pub fn print_report(report: &PackReport, logger: &ConsoleLogger, cwd: &Path) {
    let style = &logger.style;
    let out_dir = out_dir_label(cwd, &report.out_dir);

    let mut parts = vec![count(report.frames, "frame")];
    if report.sprites > 0 {
        parts.push(count(report.sprites, "sprite"));
    }
    if report.animations > 0 {
        parts.push(count(report.animations, "animation"));
    }
    parts.push(count(report.pages.len(), "page"));

    let mut lines = Vec::new();
    lines.push(format!(
        "{} packed {} → {}",
        style.green("✓"),
        parts.join(" · "),
        style.bold(&out_dir)
    ));

    for page in &report.pages {
        lines.push(format!(
            "  {}  {}×{} · {}  {}",
            style.cyan(&page.file),
            page.width,
            page.height,
            format_bytes(page.bytes as u64),
            style.dim(&format!("({} frames)", page.frames))
        ));
    }
    for manifest in &report.manifests {
        lines.push(format!("  {}", style.cyan(manifest)));
    }

    let delta = if report.source_bytes > 0 {
        report.atlas_bytes as f64 / report.source_bytes as f64
    } else {
        0.0
    };
    let delta_label = if report.source_bytes > 0 {
        let sign = if delta <= 1.0 { "−" } else { "+" };
        let percent = ((1.0 - delta) * 100.0).round().abs();
        format!(
            "source {} → atlas {} ({sign}{percent}%)",
            format_bytes(report.source_bytes),
            format_bytes(report.atlas_bytes as u64)
        )
    } else {
        format!("atlas {}", format_bytes(report.atlas_bytes as u64))
    };
    lines.push(format!(
        "  {}",
        style.dim(&format!("{delta_label} · {} ms", report.duration_ms))
    ));

    if report.dry_run {
        lines.push(format!("  {}", style.dim("dry run — no files written")));
    } else if let Some(check) = &report.check {
        if check.ok {
            lines.push(format!("  {} artifacts are up to date", style.green("✓")));
        } else {
            // The sources, the config or the packer itself changed after the last pack.
            lines.push(format!(
                "  {} artifacts are stale — sources or config changed since the last pack:",
                style.red("✗")
            ));
            lines.extend(
                check
                    .differences
                    .iter()
                    .map(|difference| format!("    {difference}")),
            );
        }
    } else {
        let mut wrote = format!("wrote {}", count(report.written.len(), "file"));
        if !report.removed.is_empty() {
            wrote.push_str(&format!(
                ", removed {} stale files: {}",
                report.removed.len(),
                report.removed.join(", ")
            ));
        }
        lines.push(format!("  {}", style.dim(&wrote)));
    }

    logger.info(&lines.join("\n"));
    for warning in &report.warnings {
        logger.warn(warning);
    }
}

/// `3 pages`, `1 page`.
fn count(value: usize, noun: &str) -> String {
    format!("{value} {noun}{}", if value == 1 { "" } else { "s" })
}

fn out_dir_label(cwd: &Path, out_dir: &Path) -> String {
    pathdiff::diff_paths(out_dir, cwd)
        // The report speaks in forward slashes, on Windows too.
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        .filter(|relative| !relative.is_empty())
        .unwrap_or_else(|| ".".to_string())
}

/// `8704` -> `8.5 KB`, `512` -> `512 B`.
pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    const UNITS: [&str; 3] = ["KB", "MB", "GB"];
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let number = if value < 10.0 {
        format!("{value:.1}")
    } else {
        format!("{}", value.round())
    };
    format!("{number} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_scales_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1331), "1.3 KB");
        assert_eq!(format_bytes(10_240), "10 KB");
        assert_eq!(format_bytes(8_704), "8.5 KB");
        assert_eq!(format_bytes(3 * 1024 * 1024), "3.0 MB");
        assert_eq!(format_bytes(1536 * 1024), "1.5 MB");
    }

    #[test]
    fn out_dir_is_shown_relative_to_the_working_directory() {
        let cwd = Path::new("/work/project");
        assert_eq!(out_dir_label(cwd, Path::new("/work/project/out")), "out");
        assert_eq!(out_dir_label(cwd, Path::new("/work/project")), ".");
        assert_eq!(out_dir_label(cwd, Path::new("/work/other")), "../other");
    }

    #[test]
    fn counts_pluralize() {
        assert_eq!(count(1, "page"), "1 page");
        assert_eq!(count(3, "page"), "3 pages");
        assert_eq!(count(0, "file"), "0 files");
    }
}
