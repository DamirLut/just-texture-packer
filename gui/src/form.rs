//! The config on the right: every option of the config file with what it does, and the
//! TexturePacker setting it answers to.

use raven::Rid;
use serde_json::{Value, json};

use just_texture_packer::utils::json_number;

use crate::ffi;
use crate::model::{Workspace, strings};

/// How a value is edited, and what values are allowed.
#[derive(Clone, Copy)]
enum Control {
    Check,
    Number {
        min: f64,
        max: f64,
        step: f64,
        decimals: u32,
    },
    /// Every accepted value with its label.
    Choice(&'static [(&'static str, &'static str)]),
    /// Every accepted number with its label.
    ChoiceNumber(&'static [(i64, &'static str)]),
    Text,
    /// Whether the pixi manifest is written at all.
    Manifest,
}

struct Field {
    path: &'static [&'static str],
    label: &'static str,
    help: &'static str,
    /// The TexturePacker setting this option answers to, with its panel.
    texturepacker: &'static str,
    control: Control,
}

struct Section {
    title: &'static str,
    fields: &'static [Field],
}

const TEXT: Control = Control::Text;
const SWITCH: Control = Control::Check;
const fn integer(min: f64, max: f64, step: f64) -> Control {
    Control::Number {
        min,
        max,
        step,
        decimals: 0,
    }
}

const SECTIONS: &[Section] = &[
    Section {
        title: "Output",
        fields: &[
            Field {
                path: &["output", "dir"],
                label: "Output folder",
                help: "Where the pages and the manifests are written, relative to this config file.",
                texturepacker: "Texture › Texture file, Data › Data file",
                control: TEXT,
            },
            Field {
                path: &["output", "name"],
                label: "Atlas name",
                help: "Base name of the pages and the manifests: atlas → atlas.png, atlas.json.",
                texturepacker: "Texture › Texture file",
                control: TEXT,
            },
        ],
    },
    Section {
        title: "Atlas",
        fields: &[
            Field {
                path: &["atlas", "maxWidth"],
                label: "Max width",
                help: "The largest width a page may take.",
                texturepacker: "Layout › Max Size",
                control: integer(16.0, 16384.0, 16.0),
            },
            Field {
                path: &["atlas", "maxHeight"],
                label: "Max height",
                help: "The largest height a page may take.",
                texturepacker: "Layout › Max Size",
                control: integer(16.0, 16384.0, 16.0),
            },
            Field {
                path: &["atlas", "powerOfTwo"],
                label: "Power of two",
                help: "Round every page up to a size that is a power of two.",
                texturepacker: "Layout › Size Constraints: POT",
                control: SWITCH,
            },
            Field {
                path: &["atlas", "maxPages"],
                label: "Max pages",
                help: "Pages the sprites may take; what does not fit is an error.",
                texturepacker: "Layout › Multipack",
                control: integer(1.0, 1024.0, 1.0),
            },
            Field {
                path: &["atlas", "allowRotation"],
                label: "Allow rotation",
                help: "Turn sprites by 90° to fill the pages better.",
                texturepacker: "Layout › Allow rotation",
                control: SWITCH,
            },
            Field {
                path: &["atlas", "sort"],
                label: "Sort by",
                help: "Order in which the sprites are placed; the largest first packs tightest.",
                texturepacker: "Layout › Sort by",
                control: Control::Choice(&[
                    ("area-desc", "Largest first"),
                    ("height-desc", "Tallest first"),
                    ("width-desc", "Widest first"),
                    ("name", "By name"),
                ]),
            },
            Field {
                path: &["atlas", "padding"],
                label: "Shape padding",
                help: "Transparent gap between sprites.",
                texturepacker: "Sprites › Shape padding",
                control: integer(0.0, 64.0, 1.0),
            },
            Field {
                path: &["atlas", "extrude"],
                label: "Extrude",
                help: "Edge pixels repeated around every sprite, so sampling never bleeds into a neighbour.",
                texturepacker: "Sprites › Extrude",
                control: integer(0.0, 8.0, 1.0),
            },
            Field {
                path: &["atlas", "pageNaming"],
                label: "Page naming",
                help: "File name of a page: {name} is the atlas name, {page} is empty for the first page and -2, -3… after.",
                texturepacker: "Texture › Texture file",
                control: TEXT,
            },
        ],
    },
    Section {
        title: "Sprites",
        fields: &[
            Field {
                path: &["crop", "mode"],
                label: "Trim mode",
                help: "Trim removes the fully transparent borders of every sprite.",
                texturepacker: "Sprites › Trim mode",
                control: Control::Choice(&[("auto", "Trim"), ("none", "Keep as is")]),
            },
            Field {
                path: &["crop", "threshold"],
                label: "Transparency threshold",
                help: "Alpha at or below this counts as transparent.",
                texturepacker: "Sprites › Transparency threshold",
                control: integer(0.0, 255.0, 1.0),
            },
            Field {
                path: &["crop", "animations"],
                label: "Animation frames",
                help: "One rect for an animation keeps its frames aligned; a rect per frame is tighter.",
                texturepacker: "",
                control: Control::Choice(&[
                    ("union", "One rect per animation"),
                    ("per-frame", "One rect per frame"),
                ]),
            },
        ],
    },
    Section {
        title: "Names",
        fields: &[
            Field {
                path: &["naming", "template"],
                label: "Sprite names",
                help: "Placeholders: {path} {name} {dir} {ext}. With {path}, ui/button.png is ui/button.",
                texturepacker: "Data › Trim sprite names, Prepend folder name",
                control: TEXT,
            },
            Field {
                path: &["naming", "frameTemplate"],
                label: "Frame names",
                help: "Placeholders: {name} {index} {path} {dir}. {index:03} pads the number.",
                texturepacker: "",
                control: TEXT,
            },
        ],
    },
    Section {
        title: "Animations",
        fields: &[
            Field {
                path: &["animations", "auto"],
                label: "Auto-detect",
                help: "Numbered files and animated files become animations.",
                texturepacker: "Data › Auto-detect animations",
                control: SWITCH,
            },
            Field {
                path: &["animations", "animatedFiles"],
                label: "Animated files",
                help: "A GIF or an animated WebP is one animation.",
                texturepacker: "",
                control: SWITCH,
            },
            Field {
                path: &["animations", "sequences"],
                label: "Numbered files",
                help: "name_001.png, name_002.png… are one animation.",
                texturepacker: "",
                control: SWITCH,
            },
            Field {
                path: &["animations", "sequencePattern"],
                label: "Sequence pattern",
                help: "A regex with name and index groups, applied to the file name without its extension.",
                texturepacker: "",
                control: TEXT,
            },
            Field {
                path: &["animations", "minSequenceLength"],
                label: "Min sequence length",
                help: "Fewer numbered files than this stay single sprites.",
                texturepacker: "",
                control: integer(2.0, 100000.0, 1.0),
            },
            Field {
                path: &["animations", "defaultFrameDuration"],
                label: "Frame duration",
                help: "For the frames of a file without timing, in ms.",
                texturepacker: "",
                control: integer(1.0, 60000.0, 10.0),
            },
        ],
    },
    Section {
        title: "Manifest",
        fields: &[
            Field {
                path: &["manifests"],
                label: "PixiJS spritesheet",
                help: "Write the JSON that PixiJS reads next to the pages.",
                texturepacker: "Data › Data Format",
                control: Control::Manifest,
            },
            Field {
                path: &["manifests", "0", "version"],
                label: "PixiJS version",
                help: "Written to meta.version.",
                texturepacker: "",
                control: Control::ChoiceNumber(&[
                    (5, "PixiJS 5"),
                    (6, "PixiJS 6"),
                    (7, "PixiJS 7"),
                    (8, "PixiJS 8"),
                ]),
            },
            Field {
                path: &["manifests", "0", "includeAnimations"],
                label: "Animations",
                help: "The animations map: every animation with the names of its frames.",
                texturepacker: "",
                control: SWITCH,
            },
            Field {
                path: &["manifests", "0", "includeAnimationMeta"],
                label: "Animation timings",
                help: "meta.animations with the frames, the duration and the fps of each animation.",
                texturepacker: "",
                control: SWITCH,
            },
            Field {
                path: &["manifests", "0", "file"],
                label: "Manifest name",
                help: "File name of the first page's manifest.",
                texturepacker: "Data › Data file",
                control: TEXT,
            },
            Field {
                path: &["manifests", "0", "app"],
                label: "App name",
                help: "Written to meta.app.",
                texturepacker: "",
                control: TEXT,
            },
        ],
    },
    Section {
        title: "Encoding",
        fields: &[
            Field {
                path: &["encode", "png", "compressionLevel"],
                label: "PNG optimization",
                help: "zlib level of the pages: 9 gives the smallest files, 0 the fastest pack.",
                texturepacker: "Texture › Png Opt Level",
                control: integer(0.0, 9.0, 1.0),
            },
            Field {
                path: &["concurrency"],
                label: "Jobs",
                help: "Images decoded, and pages encoded, at once.",
                texturepacker: "",
                control: integer(1.0, 64.0, 1.0),
            },
        ],
    },
];

/// A list of strings: one text input a line.
struct ListSpec {
    path: &'static [&'static str],
    label: &'static str,
    help: &'static str,
    placeholder: &'static str,
}

const LISTS: &[ListSpec] = &[
    ListSpec {
        path: &["include"],
        label: "Include",
        help: "Globs of the files that are packed, relative to every input folder.",
        placeholder: "**/*.png",
    },
    ListSpec {
        path: &["exclude"],
        label: "Exclude",
        help: "Globs of the files that are left out.",
        placeholder: "**/unused/**",
    },
];

/// Where the controls start; the help texts hang under them.
const LABEL_WIDTH: f32 = 128.0;
const GAP: f32 = 10.0;

/// A control tied to one option.
struct Bound {
    path: &'static [&'static str],
    control: Control,
    widget: Rid,
    issue: Rid,
}

struct List {
    spec: &'static ListSpec,
    rows: Rid,
    /// The text inputs, one a line.
    inputs: Vec<Rid>,
}

#[derive(Default)]
pub struct Form {
    bound: Vec<Bound>,
    lists: Vec<List>,
}

impl Form {
    pub fn build(parent: Rid) -> Form {
        let mut form = Form::default();
        for section in SECTIONS {
            let (expander, body) = fold(section.title);
            ffi::add(parent, expander);
            for field in section.fields {
                let bound = form.field(body, field);
                form.bound.push(bound);
            }
        }
        for spec in LISTS {
            let (expander, body) = fold(spec.label);
            ffi::add(parent, expander);
            ffi::add(body, note(spec.help, 0.66));
            let rows = ffi::create(raven::R_WIDGET_VBOX);
            ffi::set_spacing(rows, 6.0);
            ffi::add(body, rows);
            ffi::add(body, list_buttons(spec));
            form.lists.push(List {
                spec,
                rows,
                inputs: Vec::new(),
            });
        }
        form
    }

    fn field(&self, parent: Rid, field: &Field) -> Bound {
        let row = ffi::create(raven::R_WIDGET_VBOX);
        let line = ffi::create(raven::R_WIDGET_HBOX);
        ffi::set_spacing(line, GAP);
        let name = ffi::label(field.label);
        ffi::set_width(name, LABEL_WIDTH - GAP);
        ffi::valign(name, raven::R_VALIGN_CENTER);
        ffi::add(line, name);
        ffi::add(row, line);
        ffi::add(parent, row);

        let indent = [LABEL_WIDTH, 4.0, 0.0, 0.0];
        if !field.help.is_empty() {
            ffi::add(row, indented(note(field.help, 0.66), indent));
        }
        if !field.texturepacker.is_empty() {
            let reference = ffi::label(&format!("TexturePacker   {}", field.texturepacker));
            ffi::wrap(reference);
            ffi::set_text_size(reference, 11.0);
            ffi::set_opacity(reference, 0.5);
            ffi::add(row, indented(reference, [LABEL_WIDTH, 1.0, 0.0, 0.0]));
        }
        let issue = indented(note("", 1.0), indent);
        ffi::set_text_color(issue, ffi::theme_color(raven::R_COLOR_DANGER));
        ffi::set_visible(issue, false);
        ffi::add(row, issue);

        let path = field.path;
        let control = field.control;
        let widget = match control {
            Control::Check | Control::Manifest => {
                let checkbox = ffi::create(raven::R_WIDGET_CHECKBOX);
                ffi::add(line, checkbox);
                match control {
                    Control::Manifest => {
                        ffi::on_checked(checkbox, crate::app::set_manifest_written)
                    }
                    _ => ffi::on_checked(checkbox, move |checked| {
                        crate::app::edit(path, json!(checked))
                    }),
                }
                checkbox
            }
            Control::Number {
                min,
                max,
                step,
                decimals,
            } => {
                let spin = number_box(min, max, step, decimals);
                ffi::fill(spin, 1.0);
                ffi::add(line, spin);
                ffi::on_number(spin, move |value| {
                    crate::app::edit(path, Value::Number(json_number(value)))
                });
                spin
            }
            Control::Choice(options) => {
                let combo = combo(line, options.iter().map(|(_, label)| *label));
                ffi::on_selected(combo, move |index| {
                    if let Some((value, _)) = options.get(index) {
                        crate::app::edit(path, json!(value));
                    }
                });
                combo
            }
            Control::ChoiceNumber(options) => {
                let combo = combo(line, options.iter().map(|(_, label)| *label));
                ffi::on_selected(combo, move |index| {
                    if let Some((number, _)) = options.get(index) {
                        crate::app::edit(path, json!(number));
                    }
                });
                combo
            }
            Control::Text => {
                let input = text_input("");
                ffi::fill(input, 1.0);
                ffi::add(line, input);
                ffi::on_text_changed(input, move |text| crate::app::edit(path, json!(text)));
                input
            }
        };
        Bound {
            path,
            control,
            widget,
            issue,
        }
    }

    /// Brings the controls in line with the config. A control the user is typing in keeps
    /// its text: a value is only pushed into a control that shows another one.
    pub fn show(&mut self, workspace: &Workspace) {
        let issues = workspace.config.as_ref().err().cloned().unwrap_or_default();
        for bound in &self.bound {
            let value = workspace.value(bound.path);
            match bound.control {
                Control::Check => {
                    let checked = value.as_bool().unwrap_or(false);
                    if ffi::is_checked(bound.widget) != checked {
                        ffi::set_checked(bound.widget, checked);
                    }
                }
                Control::Manifest => {
                    let written = !strings(value).is_empty();
                    if ffi::is_checked(bound.widget) != written {
                        ffi::set_checked(bound.widget, written);
                    }
                }
                Control::Number { .. } => {
                    let number = value.as_f64().unwrap_or(0.0);
                    if (ffi::number(bound.widget) - number).abs() > 1e-9 {
                        ffi::set_number(bound.widget, number);
                    }
                }
                Control::Choice(options) => {
                    let index = choice_index(value, options).unwrap_or(0);
                    if ffi::selection(bound.widget) != Some(index) {
                        ffi::set_selection(bound.widget, index);
                    }
                }
                Control::ChoiceNumber(options) => {
                    let index = options
                        .iter()
                        .position(|(number, _)| value.as_i64() == Some(*number))
                        .unwrap_or(0);
                    if ffi::selection(bound.widget) != Some(index) {
                        ffi::set_selection(bound.widget, index);
                    }
                }
                Control::Text => {
                    let text = value.as_str().unwrap_or("");
                    if ffi::text(bound.widget) != text {
                        ffi::set_text(bound.widget, text);
                    }
                }
            }
            let prefix = bound.path.join(".");
            let text = issues
                .iter()
                .filter(|issue| {
                    issue.starts_with(&format!("{prefix}:"))
                        || issue.starts_with(&format!("{prefix}."))
                })
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            ffi::label_set_text(bound.issue, &text);
            ffi::set_visible(bound.issue, !text.is_empty());
        }

        for list in &mut self.lists {
            let items = strings(workspace.value(list.spec.path));
            if list.inputs.len() != items.len() {
                ffi::clear_children(list.rows);
                list.inputs.clear();
                let path = list.spec.path;
                for (index, _) in items.iter().enumerate() {
                    let line = ffi::create(raven::R_WIDGET_HBOX);
                    ffi::set_spacing(line, 6.0);
                    ffi::padding(line, LABEL_WIDTH, 0.0, 0.0, 0.0);
                    let input = text_input(list.spec.placeholder);
                    ffi::fill(input, 1.0);
                    ffi::add(line, input);
                    let remove = ffi::flat_button("×");
                    ffi::set_tooltip(remove, "Remove");
                    ffi::add(line, remove);
                    ffi::on_text_changed(input, move |text| {
                        crate::app::set_list_item(path, index, text)
                    });
                    ffi::on_clicked(remove, move |_| crate::app::remove_list_item(path, index));
                    ffi::add(list.rows, line);
                    list.inputs.push(input);
                }
            }
            for (input, item) in list.inputs.iter().zip(&items) {
                if ffi::text(*input) != *item {
                    ffi::set_text(*input, item);
                }
            }
        }
    }
}

/// A section that folds under its bold name; what it holds comes back.
fn fold(title: &str) -> (Rid, Rid) {
    let expander = ffi::create(raven::R_WIDGET_EXPANDER);
    let title = raven::cstr(title);
    unsafe { raven::Rexpander_set_title(expander, title.as_ptr()) };
    let body = ffi::create(raven::R_WIDGET_VBOX);
    ffi::set_spacing(body, 14.0);
    ffi::add(expander, body);
    (expander, body)
}

fn note(text: &str, opacity: f32) -> Rid {
    let label = ffi::label(text);
    ffi::wrap(label);
    ffi::set_text_size(label, 11.5);
    ffi::set_opacity(label, opacity);
    label
}

fn indented(widget: Rid, padding: ffi::Rect) -> Rid {
    let [left, top, right, bottom] = padding;
    ffi::padding(widget, left, top, right, bottom);
    widget
}

fn number_box(min: f64, max: f64, step: f64, decimals: u32) -> Rid {
    let spin = ffi::create(raven::R_WIDGET_SPIN_BOX);
    unsafe {
        raven::Rspin_box_set_range(spin, min, max);
        raven::Rspin_box_set_step(spin, step);
        raven::Rspin_box_set_decimals(spin, decimals as i32);
        raven::Rspin_box_set_buttons(spin, 1);
    }
    spin
}

fn combo(line: Rid, labels: impl Iterator<Item = &'static str>) -> Rid {
    let combo = ffi::create(raven::R_WIDGET_COMBO_BOX);
    for label in labels {
        ffi::add_item(combo, label);
    }
    ffi::fill(combo, 1.0);
    ffi::add(line, combo);
    combo
}

fn text_input(placeholder: &str) -> Rid {
    let input = ffi::create(raven::R_WIDGET_TEXT_INPUT);
    let placeholder = raven::cstr(placeholder);
    unsafe { raven::Rtext_input_set_placeholder(input, placeholder.as_ptr()) };
    input
}

fn list_buttons(spec: &ListSpec) -> Rid {
    let line = ffi::create(raven::R_WIDGET_HBOX);
    ffi::set_spacing(line, 6.0);
    ffi::padding(line, LABEL_WIDTH - 10.0, 2.0, 0.0, 0.0);
    let path = spec.path;
    button(line, "Add", move || crate::app::add_list_item(path));
    line
}

fn button(line: Rid, title: &str, on_clicked: impl Fn() + 'static) {
    let button = ffi::flat_button(title);
    ffi::on_clicked(button, move |_| on_clicked());
    ffi::add(line, button);
}

fn choice_index(value: &Value, options: &[(&str, &str)]) -> Option<usize> {
    let value = value
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| value.to_string());
    options
        .iter()
        .position(|(candidate, _)| *candidate == value)
}
