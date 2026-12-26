use regex::Regex;
use std::sync::LazyLock;

use crate::core::errors::JtpError;
use crate::utils::json_number;
use serde_json::Value;

/// The value a flag was given; `--no-<flag>` stores `Disabled`.
#[derive(Clone, Debug, PartialEq)]
pub enum FlagValue {
    Text(String),
    Number(f64),
    List(Vec<String>),
    Disabled,
}

impl FlagValue {
    /// The value as it lands in the config JSON.
    pub fn to_json(&self) -> Value {
        match self {
            FlagValue::Text(text) => Value::String(text.clone()),
            FlagValue::Number(value) => Value::Number(json_number(*value)),
            FlagValue::List(items) => Value::Array(
                items
                    .iter()
                    .map(|item| Value::String(item.clone()))
                    .collect(),
            ),
            FlagValue::Disabled => Value::Bool(false),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CliFlags {
    pub config: Option<FlagValue>,
    pub out: Option<FlagValue>,
    pub name: Option<FlagValue>,
    pub formats: Option<FlagValue>,
    pub max_width: Option<FlagValue>,
    pub max_height: Option<FlagValue>,
    pub padding: Option<FlagValue>,
    pub extrude: Option<FlagValue>,
    pub crop: Option<bool>,
    pub animations: Option<bool>,
    pub concurrency: Option<FlagValue>,
    pub dry_run: bool,
    pub check: bool,
    pub clean: bool,
    pub json: bool,
    pub verbose: bool,
    pub quiet: bool,
    pub help: bool,
    pub version: bool,
    pub force: bool,
}

#[derive(Debug)]
pub struct ParsedCli {
    pub command: String,
    pub positionals: Vec<String>,
    pub flags: CliFlags,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Config,
    Out,
    Name,
    Formats,
    MaxWidth,
    MaxHeight,
    Padding,
    Extrude,
    Crop,
    Animations,
    Concurrency,
    DryRun,
    Check,
    Clean,
    Json,
    Force,
    Verbose,
    Quiet,
    Help,
    Version,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Number,
    Boolean,
    List,
    Size,
}

const LONG_FLAGS: [(&str, Key, Kind); 22] = [
    ("config", Key::Config, Kind::Text),
    ("out", Key::Out, Kind::Text),
    ("name", Key::Name, Kind::Text),
    ("format", Key::Formats, Kind::List),
    ("formats", Key::Formats, Kind::List),
    ("max-size", Key::MaxWidth, Kind::Size),
    ("padding", Key::Padding, Kind::Number),
    ("extrude", Key::Extrude, Kind::Number),
    ("trim", Key::Crop, Kind::Boolean),
    ("crop", Key::Crop, Kind::Boolean),
    ("animations", Key::Animations, Kind::Boolean),
    ("jobs", Key::Concurrency, Kind::Number),
    ("concurrency", Key::Concurrency, Kind::Number),
    ("dry-run", Key::DryRun, Kind::Boolean),
    ("check", Key::Check, Kind::Boolean),
    ("clean", Key::Clean, Kind::Boolean),
    ("json", Key::Json, Kind::Boolean),
    ("force", Key::Force, Kind::Boolean),
    ("verbose", Key::Verbose, Kind::Boolean),
    ("quiet", Key::Quiet, Kind::Boolean),
    ("help", Key::Help, Kind::Boolean),
    ("version", Key::Version, Kind::Boolean),
];

const SHORT_FLAGS: [(&str, &str); 8] = [
    ("c", "config"),
    ("o", "out"),
    ("f", "format"),
    ("j", "jobs"),
    ("v", "verbose"),
    ("q", "quiet"),
    ("h", "help"),
    ("V", "version"),
];

static SIZE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([0-9]+)(?:[xX×*,]([0-9]+))?$").expect("static pattern"));

pub fn parse_args(argv: &[String]) -> Result<ParsedCli, JtpError> {
    let unknown = |flag: String| {
        JtpError::config_with_hint(
            format!("Unknown flag {flag}"),
            "Run `jtp --help` for the list of flags.",
        )
    };
    let mut positionals = Vec::new();
    let mut flags = CliFlags::default();
    let mut command = String::new();

    let mut index = 0;
    while let Some(arg) = argv.get(index).map(String::as_str) {
        if arg == "--" {
            positionals.extend(argv[index + 1..].iter().cloned());
            break;
        }

        if let Some(long) = arg.strip_prefix("--") {
            let (raw_name, inline_value) = split_once(long, '=');
            let (negated, name) = raw_name
                .strip_prefix("no-")
                .map_or((false, raw_name), |rest| (true, rest));
            let Some((_, key, kind)) = LONG_FLAGS.iter().find(|(long, _, _)| *long == name) else {
                return Err(unknown(format!("--{name}")));
            };
            if negated {
                match kind {
                    Kind::Boolean => flags.set_switch(*key, false),
                    _ => flags.take_value(*key, FlagValue::Disabled),
                }
                index += 1;
                continue;
            }
            let value = match kind {
                Kind::Boolean => None,
                _ => inline_value
                    .map(str::to_string)
                    .or_else(|| argv.get(index + 1).cloned()),
            };
            apply_flag(&mut flags, *key, *kind, value, name)?;
            index += match kind {
                Kind::Boolean => 1,
                _ if inline_value.is_some() => 1,
                _ => 2,
            };
            continue;
        }

        if arg.len() > 1 && arg.starts_with('-') {
            let short = &arg[1..];
            let Some((_, long_name)) = SHORT_FLAGS.iter().find(|(letter, _)| *letter == short)
            else {
                return Err(unknown(format!("-{short}")));
            };
            let (_, key, kind) = LONG_FLAGS
                .iter()
                .find(|(long, _, _)| *long == *long_name)
                .expect("short flags name a long flag");
            let value = match kind {
                Kind::Boolean => None,
                _ => argv.get(index + 1).cloned(),
            };
            apply_flag(&mut flags, *key, *kind, value, long_name)?;
            index += match kind {
                Kind::Boolean => 1,
                _ => 2,
            };
            continue;
        }

        if command.is_empty() {
            command = arg.to_string();
        } else {
            positionals.push(arg.to_string());
        }
        index += 1;
    }

    if flags.version && command.is_empty() {
        command = "version".to_string();
    }
    if flags.help && command.is_empty() {
        command = "help".to_string();
    }
    if command.is_empty() {
        command = "help".to_string();
    }

    Ok(ParsedCli {
        command,
        positionals,
        flags,
    })
}

fn apply_flag(
    flags: &mut CliFlags,
    key: Key,
    kind: Kind,
    value: Option<String>,
    name: &str,
) -> Result<(), JtpError> {
    let requires_value = || JtpError::config(format!("Flag --{name} requires a value"));
    match kind {
        Kind::Boolean => flags.set_switch(key, true),
        Kind::Text => flags.take_value(key, FlagValue::Text(value.ok_or_else(requires_value)?)),
        Kind::List => {
            let value = value.ok_or_else(requires_value)?;
            flags.take_value(
                key,
                FlagValue::List(
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|item| !item.is_empty())
                        .map(str::to_string)
                        .collect(),
                ),
            );
        }
        Kind::Number => {
            let given = value.unwrap_or_else(|| "undefined".to_string());
            let parsed = given
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|parsed| parsed.is_finite() && *parsed >= 0.0)
                .ok_or_else(|| {
                    JtpError::config(format!(
                        "Flag --{name} expects a non-negative number, got \"{given}\""
                    ))
                })?;
            flags.take_value(key, FlagValue::Number(parsed));
        }
        Kind::Size => {
            let given = value.unwrap_or_default();
            let caps = SIZE.captures(&given).ok_or_else(|| {
                JtpError::config(format!(
                    "Flag --{name} expects WxH (e.g. 2048x2048), got \"{given}\""
                ))
            })?;
            let width = caps.get(1).expect("width group").as_str();
            let height = caps.get(2).map_or(width, |group| group.as_str());
            let parsed =
                |digits: &str| FlagValue::Number(digits.parse::<f64>().expect("digits parse"));
            flags.take_value(Key::MaxWidth, parsed(width));
            flags.take_value(Key::MaxHeight, parsed(height));
        }
    }
    Ok(())
}

impl CliFlags {
    fn take_value(&mut self, key: Key, value: FlagValue) {
        *match key {
            Key::Config => &mut self.config,
            Key::Out => &mut self.out,
            Key::Name => &mut self.name,
            Key::Formats => &mut self.formats,
            Key::MaxWidth => &mut self.max_width,
            Key::MaxHeight => &mut self.max_height,
            Key::Padding => &mut self.padding,
            Key::Extrude => &mut self.extrude,
            Key::Concurrency => &mut self.concurrency,
            switch => unreachable!("{switch:?} is a switch"),
        } = Some(value);
    }

    fn set_switch(&mut self, key: Key, value: bool) {
        match key {
            Key::Crop => self.crop = Some(value),
            Key::Animations => self.animations = Some(value),
            Key::DryRun => self.dry_run = value,
            Key::Check => self.check = value,
            Key::Clean => self.clean = value,
            Key::Json => self.json = value,
            Key::Force => self.force = value,
            Key::Verbose => self.verbose = value,
            Key::Quiet => self.quiet = value,
            Key::Help => self.help = value,
            Key::Version => self.version = value,
            value_flag => unreachable!("{value_flag:?} takes a value"),
        }
    }
}

fn split_once(value: &str, separator: char) -> (&str, Option<&str>) {
    match value.split_once(separator) {
        Some((head, tail)) => (head, Some(tail)),
        None => (value, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(argv: &[&str]) -> Result<ParsedCli, JtpError> {
        parse_args(&argv.iter().map(|arg| arg.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn parses_command_positional_and_flags() {
        let parsed = parse(&[
            "pack", "./assets", "--out", "dist", "--format", "pixi", "-j", "4",
        ])
        .expect("parses");
        assert_eq!(parsed.command, "pack");
        assert_eq!(parsed.positionals, ["./assets"]);
        assert_eq!(parsed.flags.out, Some(FlagValue::Text("dist".to_string())));
        assert_eq!(
            parsed.flags.formats,
            Some(FlagValue::List(vec!["pixi".to_string()]))
        );
        assert_eq!(parsed.flags.concurrency, Some(FlagValue::Number(4.0)));
    }

    #[test]
    fn supports_negation_and_inline_values() {
        let parsed = parse(&[
            "pack",
            "--no-trim",
            "--max-size=512x256",
            "--dry-run",
            "--name=sheet",
        ])
        .expect("parses");
        assert_eq!(parsed.flags.crop, Some(false));
        assert_eq!(
            (parsed.flags.max_width, parsed.flags.max_height),
            (
                Some(FlagValue::Number(512.0)),
                Some(FlagValue::Number(256.0))
            )
        );
        assert!(parsed.flags.dry_run);
        assert_eq!(
            parsed.flags.name,
            Some(FlagValue::Text("sheet".to_string()))
        );
        assert_eq!(
            parse(&["pack", "--max-size=1X2"])
                .expect("parses")
                .flags
                .max_height,
            Some(FlagValue::Number(2.0))
        );
        assert_eq!(
            parse(&["pack", "--max-size=64"])
                .expect("parses")
                .flags
                .max_height,
            Some(FlagValue::Number(64.0))
        );
        assert_eq!(
            parse(&["pack", "--no-out"]).expect("parses").flags.out,
            Some(FlagValue::Disabled)
        );
    }

    #[test]
    fn boolean_flags_do_not_swallow_the_next_argument() {
        let parsed =
            parse(&["pack", "./assets", "--dry-run", "-q", "--json", "--clean"]).expect("parses");
        assert!(
            parsed.flags.dry_run && parsed.flags.quiet && parsed.flags.json && parsed.flags.clean
        );
        assert_eq!(parsed.positionals, ["./assets"]);
    }

    #[test]
    fn defaults_to_help() {
        assert_eq!(parse(&[]).expect("parses").command, "help");
        assert_eq!(parse(&["--help"]).expect("parses").command, "help");
        assert_eq!(parse(&["--version"]).expect("parses").command, "version");
        assert_eq!(parse(&["pack", "--help"]).expect("parses").command, "pack");
    }

    #[test]
    fn rejects_unknown_flags_and_bad_values() {
        assert_eq!(
            parse(&["pack", "--nope"]).unwrap_err().message,
            "Unknown flag --nope"
        );
        assert_eq!(
            parse(&["pack", "-z"]).unwrap_err().message,
            "Unknown flag -z"
        );
        assert_eq!(
            parse(&["pack", "--out"]).unwrap_err().message,
            "Flag --out requires a value"
        );
        assert_eq!(
            parse(&["pack", "-c"]).unwrap_err().message,
            "Flag --config requires a value"
        );
        assert_eq!(
            parse(&["pack", "--padding", "abc"]).unwrap_err().message,
            "Flag --padding expects a non-negative number, got \"abc\""
        );
        assert_eq!(
            parse(&["pack", "--padding", "-1"]).unwrap_err().message,
            "Flag --padding expects a non-negative number, got \"-1\""
        );
        assert_eq!(
            parse(&["pack", "--padding"]).unwrap_err().message,
            "Flag --padding expects a non-negative number, got \"undefined\""
        );
        // A single number means a square page; validation rejects the too small size later.
        let square = parse(&["pack", "--max-size", "12"]).expect("parses").flags;
        assert_eq!(
            (square.max_width, square.max_height),
            (Some(FlagValue::Number(12.0)), Some(FlagValue::Number(12.0)))
        );
        assert_eq!(
            parse(&["pack", "--max-size"]).unwrap_err().message,
            "Flag --max-size expects WxH (e.g. 2048x2048), got \"\""
        );
        // A comma is a separator too.
        let comma = parse(&["pack", "--max-size", "1,2"]).expect("parses").flags;
        assert_eq!(
            (comma.max_width, comma.max_height),
            (Some(FlagValue::Number(1.0)), Some(FlagValue::Number(2.0)))
        );
        assert_eq!(
            parse(&["pack", "--max-size", "1x"]).unwrap_err().message,
            "Flag --max-size expects WxH (e.g. 2048x2048), got \"1x\""
        );
    }

    #[test]
    fn double_dash_makes_the_rest_positional() {
        let parsed = parse(&["pack", "--", "--weird-dir"]).expect("parses");
        assert_eq!(parsed.positionals, ["--weird-dir"]);
    }
}
