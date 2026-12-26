//! Differential tests against the golden corpus in `tests/parity/cases`.
//!
//! The corpus was recorded from the TypeScript implementation (see the `typescript-final` git tag):
//! for every case the harness rebuilds the same workspace, runs the binary with the same arguments
//! and compares stdout, stderr, exit codes, the output tree and the produced files byte for byte.
//! Pages are compared pixel by pixel, since the PNG encoder bytes differ from sharp's by design.
//! Values that legitimately vary between implementations (durations, sizes, hashes, versions,
//! decoder messages) are normalized to placeholders on both sides.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};

use regex::Regex;
use serde_json::Value;

const CASES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/parity/cases");
const MAX_REPORTED_LINES: usize = 12;

#[test]
fn parity_corpus() {
    let mut failed = Vec::new();
    let mut total = 0usize;
    let mut paths: Vec<PathBuf> = fs::read_dir(CASES)
        .expect("cases directory")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.is_dir())
        .collect();
    paths.sort();
    for case in &paths {
        total += 1;
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        if let Err(report) = run_case(case) {
            failed.push(format!("FAIL {name}\n{report}"));
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} cases diverge:\n{}",
        failed.len(),
        total,
        failed.join("\n")
    );
}

fn run_case(case: &Path) -> Result<(), String> {
    let spec: Value =
        serde_json::from_str(&fs::read_to_string(case.join("case.json")).expect("case.json"))
            .expect("case spec");
    let steps = spec["steps"].as_array().expect("steps");
    let tolerance = spec["pixelTolerance"].as_u64().unwrap_or(0) as u32;
    let skip_output_content = spec["skipOutputContent"].as_bool().unwrap_or(false);

    let root = workspace(case);
    fs::create_dir_all(&root).expect("workspace");
    let input = case.join("input");
    if input.is_dir() {
        copy_tree(&input, &root);
    }

    let mut failures = Vec::new();
    let no_files: Vec<Value> = Vec::new();
    let empty: Vec<Value> = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        for file in step["add"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .filter_map(Value::as_str)
        {
            copy_tree(
                &case.join("steps").join(index.to_string()).join(file),
                &root.join(file),
            );
        }
        for file in step["remove"]
            .as_array()
            .unwrap_or(&no_files)
            .iter()
            .filter_map(Value::as_str)
        {
            let _ = fs::remove_file(root.join(file));
        }

        let args: Vec<String> = step["args"]
            .as_array()
            .expect("args")
            .iter()
            .map(|arg| arg.as_str().expect("string arg").to_string())
            .collect();
        let output = Command::new(env!("CARGO_BIN_EXE_jtp"))
            .args(&args)
            .current_dir(&root)
            .stdin(Stdio::null())
            .output()
            .expect("spawn jtp");

        let expected = case.join("expected").join(format!("step-{index}"));
        compare_text(
            &normalize(&read_or(&expected.join("stdout.txt")), &root),
            &normalize(&text(&output.stdout), &root),
            "stdout",
            &mut failures,
        );
        compare_text(
            &normalize(&read_or(&expected.join("stderr.txt")), &root),
            &normalize(&text(&output.stderr), &root),
            "stderr",
            &mut failures,
        );
        let exit_code = format!("{}\n", output.status.code().unwrap_or(-1));
        compare_text(
            &normalize(&read_or(&expected.join("exit_code")), &root),
            &exit_code,
            "exit code",
            &mut failures,
        );
    }

    compare_tree(case, &root, &mut failures);
    if !skip_output_content {
        compare_contents(case, &root, tolerance, &mut failures);
    }
    let _ = fs::remove_dir_all(&root);
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

// ---------------------------------------------------------------------------
// comparisons
// ---------------------------------------------------------------------------

fn compare_text(expected: &str, actual: &str, what: &str, failures: &mut Vec<String>) {
    if expected == actual {
        return;
    }
    let expected_lines: Vec<&str> = expected.lines().collect();
    let actual_lines: Vec<&str> = actual.lines().collect();
    let mut report = format!("  {what} differs:");
    let mut reported = 0;
    for index in 0..expected_lines.len().max(actual_lines.len()) {
        let want = expected_lines.get(index).copied().unwrap_or("<missing>");
        let got = actual_lines.get(index).copied().unwrap_or("<missing>");
        if want != got {
            report.push_str(&format!("\n    - {want}\n    + {got}"));
            reported += 1;
            if reported == MAX_REPORTED_LINES {
                report.push_str("\n    …");
                break;
            }
        }
    }
    failures.push(report);
}

fn compare_tree(case: &Path, root: &Path, failures: &mut Vec<String>) {
    let expected = fs::read_to_string(case.join("expected/tree.txt")).expect("tree.txt");
    let mut actual: Vec<String> = files_under(root)
        .into_iter()
        .map(|path| {
            path.strip_prefix(root)
                .expect("relative")
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/")
        })
        .collect();
    actual.sort();
    let wanted: Vec<&str> = expected.lines().filter(|line| !line.is_empty()).collect();
    let missing: Vec<&&str> = wanted
        .iter()
        .filter(|file| !actual.iter().any(|path| path == *file))
        .collect();
    let extra: Vec<&String> = actual
        .iter()
        .filter(|path| !wanted.contains(&path.as_str()))
        .collect();
    if !missing.is_empty() || !extra.is_empty() {
        let mut report = String::from("  file tree differs:");
        for file in missing {
            report.push_str(&format!("\n    - {file}"));
        }
        for file in extra {
            report.push_str(&format!("\n    + {file}"));
        }
        failures.push(report);
    }
}

fn compare_contents(case: &Path, root: &Path, tolerance: u32, failures: &mut Vec<String>) {
    let expected_dir = case.join("expected/output");
    if !expected_dir.is_dir() {
        return;
    }
    for entry in files_under(&expected_dir) {
        let rel = entry
            .strip_prefix(&expected_dir)
            .expect("relative")
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/");
        let actual = root.join(&rel);
        let Ok(expected_bytes) = fs::read(&entry) else {
            continue;
        };
        let Ok(actual_bytes) = fs::read(&actual) else {
            failures.push(format!("  {rel} is missing"));
            continue;
        };
        if is_png(&expected_bytes) && is_png(&actual_bytes) {
            compare_pixels(&rel, &expected_bytes, &actual_bytes, tolerance, failures);
        } else {
            let expected_text = String::from_utf8_lossy(&expected_bytes);
            let actual_text = String::from_utf8_lossy(&actual_bytes);
            if PATTERNS.hash.replace_all(&expected_text, "<HASH>")
                != PATTERNS.hash.replace_all(&actual_text, "<HASH>")
            {
                failures.push(format!(
                    "  {rel} differs ({} vs {} bytes)\n    expected: {}\n    actual:   {}",
                    expected_bytes.len(),
                    actual_bytes.len(),
                    first_difference(&expected_text, &actual_text),
                    first_difference(&actual_text, &expected_text),
                ));
            }
        }
    }
}

fn compare_pixels(
    name: &str,
    expected: &[u8],
    actual: &[u8],
    tolerance: u32,
    failures: &mut Vec<String>,
) {
    let want = image::load_from_memory_with_format(expected, image::ImageFormat::Png)
        .expect("golden png decodes")
        .to_rgba8();
    let got = match image::load_from_memory_with_format(actual, image::ImageFormat::Png) {
        Ok(image) => image.to_rgba8(),
        Err(error) => {
            failures.push(format!("  {name} does not decode: {error}"));
            return;
        }
    };
    if want.dimensions() != got.dimensions() {
        failures.push(format!(
            "  {name} is {}x{}, expected {}x{}",
            got.width(),
            got.height(),
            want.width(),
            want.height()
        ));
        return;
    }
    let mut worst = 0u32;
    let mut worst_at = (0usize, 0);
    for (index, (want_pixel, got_pixel)) in want.pixels().zip(got.pixels()).enumerate() {
        let delta = want_pixel
            .0
            .iter()
            .zip(got_pixel.0.iter())
            .map(|(a, b)| u32::from(a.abs_diff(*b)))
            .max()
            .unwrap_or(0);
        if delta > worst {
            worst = delta;
            worst_at = (index / want.width() as usize, index % want.width() as usize);
        }
    }
    if worst > tolerance {
        failures.push(format!(
            "  {name} pixels differ by {worst} at {worst_at:?} (tolerance {tolerance})"
        ));
    }
}

/// The first position where the texts differ, for the failure report.
fn first_difference(mine: &str, other: &str) -> String {
    let common = mine
        .chars()
        .zip(other.chars())
        .take_while(|(a, b)| a == b)
        .count();
    let start = mine
        .char_indices()
        .nth(common.saturating_sub(20))
        .map_or(0, |(index, _)| index);
    mine[start..].chars().take(120).collect()
}

fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G'])
}

// ---------------------------------------------------------------------------
// normalization, identical to what the recorder did
// ---------------------------------------------------------------------------

fn normalize(input: &str, root: &Path) -> String {
    let real_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    // The goldens speak in forward slashes and \n: Windows paths say \ where they say /,
    // canonicalize hands its verbatim \\?\ prefix over, and a checkout with autocrlf
    // hands the goldens back with \r\n.
    let plain_of = |path: &Path| {
        path.to_string_lossy()
            .replace("\\\\?\\", "")
            .replace(['\\', '/'], "/")
    };
    let text = input
        .replace("\\\\?\\", "")
        .replace('\r', "")
        .replace("\\\\", "/")
        .replace('\\', "/")
        .replace(plain_of(&real_root).as_str(), "<ROOT>")
        .replace(plain_of(root).as_str(), "<ROOT>");
    let patterns = &*PATTERNS;
    let text = patterns
        .root_tokens
        .replace_all(&text, |caps: &regex::Captures| {
            format!(
                "<ROOT>{}",
                caps["token"].replace(std::path::MAIN_SEPARATOR, "/")
            )
        });
    let text = patterns
        .summary_label
        .replace_all(&text, |caps: &regex::Captures| {
            format!(
                "{}{}{}",
                &caps["head"],
                caps["label"].replace(std::path::MAIN_SEPARATOR, "/"),
                &caps["tail"]
            )
        });
    let text = patterns.version.replace_all(&text, "<VERSION>");
    let text = patterns.hash.replace_all(&text, "<HASH>");
    let text = patterns.duration.replace_all(&text, "<MS> ms");
    let text = patterns
        .duration_field
        .replace_all(&text, r#""durationMs": <MS>"#);
    let text = patterns.size.replace_all(&text, "<SIZE>");
    let text = patterns.percent.replace_all(&text, "<PCT>");
    let text = patterns
        .atlas_bytes
        .replace_all(&text, r#""atlasBytes": <N>"#);
    let text = patterns.bytes.replace_all(&text, r#""bytes": <N>"#);
    let text = patterns.codec.replace_all(&text, "• codec  <CODEC>");
    let text = patterns
        .read_reason
        .replace_all(&text, "${prefix} <REASON>");
    let text = patterns
        .config_reason
        .replace_all(&text, "${prefix} <REASON>");
    let text = patterns
        .pattern_reason
        .replace_all(&text, "${prefix} <REASON>");
    let text = patterns
        .init_usage
        .replace_all(&text, "jtp init [dir] [--force]");
    let text = text.replace("packer.config.* in <dir>", "packer.config.json in <dir>");
    // AVIF support was dropped, so the default include pattern lost its avif entry.
    text.replace("**/*.{jpg,jpeg,webp,gif,avif}", "<IMAGE_INCLUDE>")
        .replace("**/*.{jpg,jpeg,webp,gif}", "<IMAGE_INCLUDE>")
}

struct Patterns {
    root_tokens: Regex,
    summary_label: Regex,
    version: Regex,
    hash: Regex,
    duration: Regex,
    duration_field: Regex,
    size: Regex,
    percent: Regex,
    atlas_bytes: Regex,
    bytes: Regex,
    codec: Regex,
    read_reason: Regex,
    config_reason: Regex,
    pattern_reason: Regex,
    init_usage: Regex,
}

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| Patterns {
    root_tokens: Regex::new(r#"<ROOT>(?<token>[^\s"']*)"#).expect("static pattern"),
    summary_label: Regex::new(r"^(?<head>✓ )(?<label>[^\n]*?)(?<tail>: \d+ pages?\b)")
        .expect("static pattern"),
    version: Regex::new(&format!(
        r"(?m)^{}$",
        regex::escape(env!("CARGO_PKG_VERSION"))
    ))
    .expect("static pattern"),
    hash: Regex::new(r"\b[0-9a-f]{64}\b").expect("static pattern"),
    duration: Regex::new(r"\b\d+ ms\b").expect("static pattern"),
    duration_field: Regex::new(r#""durationMs": \d+"#).expect("static pattern"),
    size: Regex::new(r"\b\d+(?:\.\d+)? (?:B|KB|MB|GB)\b").expect("static pattern"),
    percent: Regex::new("[−+]\\d+%").expect("static pattern"),
    atlas_bytes: Regex::new(r#""atlasBytes": \d+"#).expect("static pattern"),
    bytes: Regex::new(r#""bytes": \d+"#).expect("static pattern"),
    codec: Regex::new(r"• codec  \w+").expect("static pattern"),
    read_reason: Regex::new(
        r"(?m)^(?<prefix>(?:error )?Cannot (?:read|decode|encode) [^\n]*?:) .*$",
    )
    .expect("static pattern"),
    config_reason: Regex::new(r"(?m)^(?<prefix>(?:error )?Cannot load config [^\n]*?:) .*$")
        .expect("static pattern"),
    pattern_reason: Regex::new(
        r#"(?m)^(?<prefix>(?:error )?Invalid animations\.sequencePattern "[^\n]*":) .*$"#,
    )
    .expect("static pattern"),
    init_usage: Regex::new(r"jtp init \[dir\] \[--json\] \[--force\]").expect("static pattern"),
});

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

fn workspace(case: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "jtp-parity-{}-{}",
        case.file_name().unwrap().to_string_lossy(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Recursively copies `from` into `to_path` (file or directory).
fn copy_tree(from: &Path, to_path: &Path) {
    if from.is_dir() {
        fs::create_dir_all(to_path).expect("create dir");
        for entry in fs::read_dir(from).expect("read dir") {
            let entry = entry.expect("entry");
            copy_tree(&entry.path(), &to_path.join(entry.file_name()));
        }
    } else if let Some(parent) = to_path.parent() {
        fs::create_dir_all(parent).expect("create parent");
        fs::copy(from, to_path).unwrap_or_else(|error| {
            panic!("copy {} -> {}: {error}", from.display(), to_path.display())
        });
    }
}

/// Every file under `root`, as `/`-separated paths relative to it.
fn files_under(root: &Path) -> Vec<PathBuf> {
    fn visit(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).expect("read dir") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                visit(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    visit(root, &mut out);
    out
}

fn read_or(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn normalize_replaces_the_root_with_a_placeholder() {
    let dir = std::env::temp_dir().join("jtp-normalize-check");
    fs::create_dir_all(&dir).expect("dir");
    let real = fs::canonicalize(&dir).expect("canonicalize");
    let raw = format!(
        "error Input directory not found: {}/--weird-dir\nhint: Pass an existing folder: jtp pack ./assets\n",
        real.display()
    );
    assert_eq!(
        normalize(&raw, &dir),
        "error Input directory not found: <ROOT>/--weird-dir\nhint: Pass an existing folder: jtp pack ./assets\n"
    );
}
