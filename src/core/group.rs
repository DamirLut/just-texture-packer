use std::cmp::Ordering;
use std::collections::HashMap;

use regex::Regex;

use super::errors::JtpError;
use super::types::{RawFrame, RawSource, SourceKind};
use crate::config::schema::Config;
use crate::utils::name::{base_name, dir_name, extension_of, format_template, strip_extension};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    /// `Animation` groups must stay on one atlas page.
    Sprite,
    Animation,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameGroup {
    pub kind: GroupKind,
    /// Sprite name or animation name.
    pub name: String,
    /// Source path relative to the input root (POSIX).
    pub source: String,
    /// The input the sources belong to, as in [`RawSource::input`].
    pub input: usize,
    pub frames: Vec<RawFrame>,
    /// Per-frame durations in ms.
    pub durations: Vec<f64>,
}

struct SequenceBucket {
    input: usize,
    dir: String,
    prefix: String,
    entries: Vec<(f64, RawSource)>,
}

/// Turns decoded sources into sprite/animation groups: multi-frame files become one animation,
/// `name_001.png` sequences one animation, everything else a standalone sprite.
pub fn build_groups(sources: Vec<RawSource>, config: &Config) -> Result<Vec<FrameGroup>, JtpError> {
    let mut groups = Vec::new();
    let mut sequences: Vec<SequenceBucket> = Vec::new();
    let mut bucket_index: HashMap<String, usize> = HashMap::new();

    let animations = &config.animations;
    let pattern = match (animations.auto, animations.sequences) {
        (true, true) => Some(compile_sequence_pattern(&animations.sequence_pattern)?),
        _ => None,
    };
    let sprite = |source: RawSource| FrameGroup {
        kind: GroupKind::Sprite,
        name: format_template(
            &config.naming.template,
            &PathVars::of(&source.rel).entries(),
        ),
        source: source.rel.clone(),
        input: source.input,
        frames: source.frames,
        durations: vec![0.0],
    };

    for source in sources {
        if animations.auto && animations.animated_files && source.kind == SourceKind::Animated {
            let durations = source
                .frames
                .iter()
                .map(|frame| duration_or(frame.duration, animations.default_frame_duration))
                .collect();
            groups.push(FrameGroup {
                kind: GroupKind::Animation,
                name: format_template(
                    &config.naming.template,
                    &PathVars::of(&source.rel).entries(),
                ),
                source: source.rel.clone(),
                input: source.input,
                frames: source.frames,
                durations,
            });
            continue;
        }

        let rel_no_ext = strip_extension(&source.rel).to_string();
        let matched = pattern
            .as_ref()
            .and_then(|pattern| match_sequence(base_name(&rel_no_ext), pattern));
        if let Some((name, index)) = matched {
            let dir = dir_name(&rel_no_ext).to_string();
            let key = format!("{}|{dir}|{name}", source.input);
            let bucket = match bucket_index.get(&key) {
                Some(&position) => &mut sequences[position],
                None => {
                    bucket_index.insert(key, sequences.len());
                    sequences.push(SequenceBucket {
                        input: source.input,
                        dir,
                        prefix: name,
                        entries: Vec::new(),
                    });
                    sequences.last_mut().expect("just pushed")
                }
            };
            bucket.entries.push((index, source));
            continue;
        }

        groups.push(sprite(source));
    }

    for mut bucket in sequences {
        bucket.entries.sort_by(|(index_a, a), (index_b, b)| {
            index_a
                .partial_cmp(index_b)
                .unwrap_or(Ordering::Equal)
                .then_with(|| a.rel.cmp(&b.rel))
        });

        if bucket.entries.len() >= animations.min_sequence_length as usize {
            let logical_path = if bucket.dir.is_empty() {
                bucket.prefix.clone()
            } else {
                format!("{}/{}", bucket.dir, bucket.prefix)
            };
            let frames: Vec<RawFrame> = bucket
                .entries
                .iter()
                .flat_map(|(_, source)| source.frames.clone())
                .collect();
            let durations = frames
                .iter()
                .map(|_| animations.default_frame_duration)
                .collect();
            groups.push(FrameGroup {
                kind: GroupKind::Animation,
                name: format_template(
                    &config.naming.template,
                    &PathVars::of(&format!("{logical_path}.png")).entries(),
                ),
                source: logical_path,
                input: bucket.input,
                frames,
                durations,
            });
            continue;
        }

        groups.extend(bucket.entries.into_iter().map(|(_, source)| sprite(source)));
    }

    groups.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(groups)
}

/// `frame.duration || fallback`.
fn duration_or(duration: f64, fallback: f64) -> f64 {
    if duration == 0.0 { fallback } else { duration }
}

/// Values behind the `{path}` `{name}` `{dir}` `{ext}` placeholders of a source path.
pub struct PathVars {
    pub path: String,
    pub name: String,
    pub dir: String,
    pub ext: String,
}

impl PathVars {
    pub fn of(rel: &str) -> Self {
        let no_ext = strip_extension(rel);
        Self {
            path: no_ext.to_string(),
            name: base_name(no_ext).to_string(),
            dir: dir_name(no_ext).to_string(),
            ext: extension_of(rel).to_string(),
        }
    }

    pub fn entries(&self) -> Vec<(&'static str, &str)> {
        vec![
            ("path", self.path.as_str()),
            ("name", self.name.as_str()),
            ("dir", self.dir.as_str()),
            ("ext", self.ext.as_str()),
        ]
    }
}

/// `vars` with `overrides` replacing or adding their keys.
pub fn template_vars<'a>(
    vars: Vec<(&'static str, &'a str)>,
    overrides: Vec<(&'static str, &'a str)>,
) -> Vec<(&'static str, &'a str)> {
    let mut merged = vars;
    for (key, value) in overrides {
        match merged.iter_mut().find(|(existing, _)| *existing == key) {
            Some(slot) => slot.1 = value,
            None => merged.push((key, value)),
        }
    }
    merged
}

fn compile_sequence_pattern(source: &str) -> Result<Regex, JtpError> {
    // The crate's error is a multi-line caret diagram; its last line names the actual problem.
    let pattern = Regex::new(source).map_err(|error| {
        let text = error.to_string();
        let reason = text
            .trim()
            .rsplit("error: ")
            .next()
            .unwrap_or(text.trim())
            .trim();
        JtpError::config(format!(
            "Invalid animations.sequencePattern \"{source}\": {reason}"
        ))
    })?;
    if !source.contains("name") || !source.contains("index") {
        return Err(JtpError::config(format!(
            "animations.sequencePattern must contain named groups \"name\" and \"index\", got \"{source}\""
        )));
    }
    Ok(pattern)
}

fn match_sequence(basename: &str, pattern: &Regex) -> Option<(String, f64)> {
    let caps = pattern.captures(basename)?;
    let name = caps
        .name("name")
        .map(|matched| matched.as_str())
        .filter(|name| !name.is_empty())?;
    let index = caps
        .name("index")?
        .as_str()
        .parse::<f64>()
        .ok()
        .filter(|index| index.is_finite())?;
    Some((name.to_string(), index))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(rel: &str, frames: usize) -> RawSource {
        RawSource {
            rel: rel.to_string(),
            input: 0,
            kind: if frames > 1 {
                SourceKind::Animated
            } else {
                SourceKind::Static
            },
            frames: (0..frames)
                .map(|index| RawFrame {
                    width: 1,
                    height: 1,
                    data: vec![index as u8, 0, 0, 255],
                    duration: if index == 0 { 0.0 } else { 40.0 },
                })
                .collect(),
        }
    }

    #[test]
    fn multi_frame_files_sequences_and_sprites_are_told_apart() {
        let config = crate::config::schema::default_config();
        let result = build_groups(
            vec![
                source("hero/idle.gif", 2),
                source("hero/run_002.png", 1),
                source("hero/run_001.png", 1),
                source("hero/attack-1.png", 1),
                source("ui/button.png", 1),
                source("hero/run_003.png", 1),
            ],
            &config,
        )
        .expect("groups");
        let names: Vec<&str> = result.iter().map(|group| group.name.as_str()).collect();
        assert_eq!(
            names,
            ["hero/attack-1", "hero/idle", "hero/run", "ui/button"]
        );
        let run = &result[2];
        assert_eq!(run.kind, GroupKind::Animation);
        assert_eq!(run.source, "hero/run");
        assert_eq!(run.frames.len(), 3);
        assert_eq!(run.durations, [100.0, 100.0, 100.0]);
        assert_eq!(result[1].durations, [100.0, 40.0]);
    }

    #[test]
    fn sequences_below_the_minimum_stay_sprites() {
        let mut config = crate::config::schema::default_config();
        config.animations.min_sequence_length = 3;
        let result = build_groups(
            vec![source("walk_1.png", 1), source("walk_2.png", 1)],
            &config,
        )
        .expect("groups");
        assert_eq!(result.len(), 2);
        assert!(result.iter().all(|group| group.kind == GroupKind::Sprite));
    }

    #[test]
    fn pattern_needs_both_named_groups() {
        let mut config = crate::config::schema::default_config();
        config.animations.sequence_pattern = r"^\d+$".to_string();
        assert!(
            build_groups(Vec::new(), &config)
                .unwrap_err()
                .message
                .contains("must contain named groups")
        );
        config.animations.sequence_pattern = "(".to_string();
        let error = build_groups(Vec::new(), &config).unwrap_err().message;
        assert!(
            error.starts_with("Invalid animations.sequencePattern \"(\": "),
            "{error}"
        );
    }

    #[test]
    fn template_vars_replace_and_add() {
        let path_vars = PathVars::of("ui/button.png");
        let vars = path_vars.entries();
        let merged = template_vars(vars, vec![("name", "run"), ("index", "7")]);
        assert_eq!(format_template("{name}_{index:03}", &merged), "run_007");
        assert_eq!(format_template("{dir}/{name}", &merged), "ui/run");
    }
}
