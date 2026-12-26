use regex::Regex;
use std::sync::LazyLock;

static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{([0-9A-Za-z_]+)(?::(0*)([0-9]+))?\}").expect("static pattern"));

/// Replaces `{var}` and zero-padded `{var:03}` placeholders; unknown names are left as-is.
pub fn format_template(template: &str, vars: &[(&str, &str)]) -> String {
    PLACEHOLDER
        .replace_all(template, |caps: &regex::Captures| {
            let Some((_, value)) = vars.iter().find(|(key, _)| *key == &caps[1]) else {
                return caps[0].to_string();
            };
            let width = caps.get(3).map_or(0, |digits| {
                digits
                    .as_str()
                    .parse::<usize>()
                    .unwrap_or(usize::MAX)
                    .min(1 << 20)
            });
            if width == 0 {
                return (*value).to_string();
            }
            let mut text = String::new();
            for _ in value.chars().count()..width {
                text.push('0');
            }
            text.push_str(value);
            text
        })
        .into_owned()
}

/// Removes the extension of the last path segment.
pub fn strip_extension(path: &str) -> &str {
    let slash = path.rfind('/').map_or(-1, |index| index as isize);
    match path.rfind('.') {
        Some(dot) if dot as isize > slash => &path[..dot],
        _ => path,
    }
}

pub fn base_name(path: &str) -> &str {
    path.rfind('/').map_or(path, |index| &path[index + 1..])
}

pub fn dir_name(path: &str) -> &str {
    path.rfind('/').map_or("", |index| &path[..index])
}

pub fn extension_of(path: &str) -> &str {
    match base_name(path).rfind('.') {
        Some(dot) => &base_name(path)[dot + 1..],
        None => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_template_supports_padding_and_unknown_vars() {
        assert_eq!(
            format_template("{name}_{index:03}", &[("name", "run"), ("index", "7")]),
            "run_007"
        );
        assert_eq!(format_template("{index:02}", &[("index", "12")]), "12");
        assert_eq!(
            format_template("{missing}/{name}", &[("name", "x")]),
            "{missing}/x"
        );
        assert_eq!(format_template("{index}", &[("index", "5")]), "5");
    }

    #[test]
    fn strips_the_extension_of_the_last_segment_only() {
        assert_eq!(strip_extension("a/b/c.png"), "a/b/c");
        assert_eq!(strip_extension("a/b.c/d"), "a/b.c/d");
        assert_eq!(strip_extension("noext"), "noext");
        assert_eq!(extension_of("a/b/c.PNG"), "PNG");
        assert_eq!(dir_name("a/b"), "a");
        assert_eq!(dir_name("a"), "");
        assert_eq!(base_name("a/b.c"), "b.c");
    }
}
