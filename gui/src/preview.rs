//! The page in the middle of the window: the atlas as the packer laid it out, the frames
//! on it, and the one under the pointer.

use raven::{REvent, Rid};

use just_texture_packer::core::pipeline::{Packed, PackedFrame, PackedPage};
use just_texture_packer::core::types::Rect as PageRect;

use crate::ffi::{self, Color, Painter, Rect};

/// Space left around a page that fits the view.
const MARGIN: f32 = 28.0;
const MIN_ZOOM: f32 = 1.0 / 64.0;
const MAX_ZOOM: f32 = 32.0;
const ZOOM_STEP: f32 = 1.25;
/// What follows the fingers moves this many units per line of a trackpad scroll.
const SCROLL_LINE: f32 = 48.0;

const CHECKER_A: Color = Color(0.16, 0.16, 0.18, 1.0);
const CHECKER_B: Color = Color(0.215, 0.215, 0.245, 1.0);
/// The frames of the file selected in the tree.
const SELECTED: Color = Color(1.0, 0.82, 0.25, 1.0);

#[derive(Clone, Copy, Default, PartialEq)]
enum Zoom {
    /// The page fits the view.
    #[default]
    Fit,
    /// Page pixels per logical unit.
    Level(f32),
}

pub struct AtlasView {
    zoom: Zoom,
    /// Where the top-left corner of the page is, in the view.
    pan: [f32; 2],
    pub page: usize,
    pub show_frames: bool,
    /// The frame under the pointer, an index into `Packed::frames`.
    pub hover: Option<usize>,
    drag: Option<[f32; 2]>,
    /// The press turned into a pan; it stays one until the button comes up.
    panning: bool,
    /// Where a press began; a release there without a pan is a click on a frame.
    pressed: Option<[f32; 2]>,
    /// The press is the second of a double click; a release without a pan fits the page.
    double: bool,
    /// A click that the app has not looked at yet: `Some(frame)` when it landed on
    /// one, `Some(None)` on the empty page, `None` while there is nothing pending.
    pub pending_click: Option<Option<usize>>,
    /// Size of the view at the last paint.
    size: [f32; 2],
    textures: Vec<Rid>,
    /// The source image of the hovered frame, decoded once and kept as a texture.
    source_peek: Option<SourcePeek>,
}

/// The source image behind the hovered frame, ready to be drawn in its card.
pub struct SourcePeek {
    pub path: String,
    texture: Rid,
    pub width: u32,
    pub height: u32,
}

impl Default for AtlasView {
    fn default() -> Self {
        AtlasView {
            zoom: Zoom::Fit,
            pan: [0.0, 0.0],
            page: 0,
            show_frames: true,
            hover: None,
            drag: None,
            panning: false,
            pressed: None,
            double: false,
            pending_click: None,
            size: [0.0, 0.0],
            textures: Vec::new(),
            source_peek: None,
        }
    }
}

impl AtlasView {
    /// The zoom of the toolbar, in percent.
    pub fn zoom_percent(&self, packed: Option<&Packed>) -> u32 {
        match current_page(packed, self.page) {
            Some(page) => (self.placement(page_size(page)).0 * 100.0).round() as u32,
            None => 100,
        }
    }

    pub fn zoom_in(&mut self, packed: Option<&Packed>) {
        self.zoom_by(ZOOM_STEP, self.middle(), packed);
    }

    pub fn zoom_out(&mut self, packed: Option<&Packed>) {
        self.zoom_by(1.0 / ZOOM_STEP, self.middle(), packed);
    }

    pub fn fit(&mut self) {
        self.zoom = Zoom::Fit;
    }

    pub fn show_page(&mut self, page: usize) {
        self.page = page;
        self.hover = None;
    }

    fn middle(&self) -> [f32; 2] {
        [self.size[0] / 2.0, self.size[1] / 2.0]
    }

    /// A new pack: a texture per page, the view back on the first page. The zoom and
    /// the pan stay: a repack of the same folder is the same page, wherever it was.
    pub fn show(&mut self, packed: &Packed) {
        self.release();
        self.textures = packed
            .pages
            .iter()
            .map(|page| {
                let texture = unsafe {
                    raven::Rtexture_create_from_pixels(
                        page.rgba.as_ptr(),
                        page.width as i32,
                        page.height as i32,
                    )
                };
                // Nearest keeps the pixels sharp while the page is enlarged.
                unsafe { raven::Rtexture_set_filter(texture, raven::R_FILTER_NEAREST) };
                texture
            })
            .collect();
        self.page = 0;
    }

    /// The view of the folder that closed is forgotten; another one starts fitted.
    pub fn forget(&mut self) {
        self.release();
        self.zoom = Zoom::Fit;
        self.pan = [0.0, 0.0];
        self.page = 0;
    }

    fn release(&mut self) {
        for texture in self.textures.drain(..) {
            unsafe { raven::Rtexture_destroy(texture) };
        }
        if let Some(peek) = self.source_peek.take() {
            unsafe { raven::Rtexture_destroy(peek.texture) };
        }
        self.pending_click = None;
        self.hover = None;
        self.drag = None;
        self.panning = false;
        self.pressed = None;
        self.double = false;
    }

    /// Whether the source image of this path is already on hand.
    pub fn peeked(&self, path: &str) -> bool {
        self.source_peek
            .as_ref()
            .is_some_and(|peek| peek.path == path)
    }

    /// Keeps the decoded source image of the hovered frame; called on the UI thread,
    /// where textures may be made.
    pub fn set_peek(&mut self, path: String, width: u32, height: u32, data: &[u8]) {
        if let Some(peek) = self.source_peek.take() {
            unsafe { raven::Rtexture_destroy(peek.texture) };
        }
        let texture = unsafe {
            raven::Rtexture_create_from_pixels(data.as_ptr(), width as i32, height as i32)
        };
        // Nearest keeps the pixels sharp while the card enlarges them.
        unsafe { raven::Rtexture_set_filter(texture, raven::R_FILTER_NEAREST) };
        self.source_peek = Some(SourcePeek {
            path,
            texture,
            width,
            height,
        });
    }

    /// An input event on the view; `true` when it changes what is drawn.
    pub fn event(&mut self, event: &REvent, packed: Option<&Packed>) -> bool {
        let at = [event.local_x, event.local_y];
        if event.type_ == raven::R_EVENT_MOUSE_MOVE {
            if let Some(last) = self.drag {
                // A press that has not left its small neighborhood is still a click;
                // once the pointer travels, the pan goes on until the button comes up.
                if !self.panning
                    && let Some(origin) = self.pressed
                {
                    let dx = at[0] - origin[0];
                    let dy = at[1] - origin[1];
                    if dx * dx + dy * dy >= 9.0 {
                        self.panning = true;
                        self.pressed = None;
                    }
                }
                if self.panning
                    && let Some(page) = current_page(packed, self.page)
                {
                    // From where the page is shown now, by the distance of THIS move.
                    let (zoom, origin) = self.placement(page_size(page));
                    self.zoom = Zoom::Level(zoom);
                    self.pan = [origin[0] + at[0] - last[0], origin[1] + at[1] - last[1]];
                }
                self.drag = Some(at);
            }
            let hover = self.frame_at(at, packed);
            let changed = hover != self.hover;
            self.hover = hover;
            return changed || self.drag.is_some();
        }
        if event.type_ == raven::R_EVENT_MOUSE_DOWN {
            // A second press where the last one began is a double click; it fits the
            // page — but only when it stays a click: a pan that starts near the last
            // click is a pan, and the fit waits for a release that never pans.
            self.double = event.clicks >= 2;
            self.drag = Some(at);
            self.panning = false;
            self.pressed = Some(at);
            self.pending_click = None;
            return true;
        }
        if event.type_ == raven::R_EVENT_MOUSE_UP {
            self.drag = None;
            self.panning = false;
            // A release where the press never turned into a pan is a click; the end
            // of a pan is not, and it leaves everything alone.
            if self.pressed.take().is_some() {
                if self.double {
                    self.fit();
                } else {
                    self.pending_click = Some(self.frame_at(at, packed));
                }
            }
            self.double = false;
            return true;
        }
        if event.type_ == raven::R_EVENT_MOUSE_WHEEL {
            if event.wheel_precise != 0 {
                self.scroll(event.wheel_x, event.wheel_y, packed);
            } else {
                self.zoom_by(ZOOM_STEP.powf(event.wheel_y), at, packed);
            }
            return true;
        }
        // The pointer is dragged away while a button is held: the view keeps it until the release.
        if event.type_ == raven::R_EVENT_MOUSE_LEAVE && self.drag.is_none() {
            return self.hover.take().is_some();
        }
        false
    }

    fn scroll(&mut self, wheel_x: f32, wheel_y: f32, packed: Option<&Packed>) {
        // A fitted page has no place of its own yet: it starts from where it is shown.
        if self.zoom == Zoom::Fit
            && let Some(page) = current_page(packed, self.page)
        {
            let (zoom, origin) = self.placement(page_size(page));
            self.zoom = Zoom::Level(zoom);
            self.pan = origin;
        }
        self.pan[0] += wheel_x * SCROLL_LINE;
        self.pan[1] += wheel_y * SCROLL_LINE;
    }

    fn zoom_by(&mut self, factor: f32, at: [f32; 2], packed: Option<&Packed>) {
        let Some(page) = current_page(packed, self.page) else {
            return;
        };
        let (shown, origin) = self.placement(page_size(page));
        let zoom = (shown * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        // The point of the page under the pointer stays under it.
        self.pan = [
            at[0] - (at[0] - origin[0]) * zoom / shown,
            at[1] - (at[1] - origin[1]) * zoom / shown,
        ];
        self.zoom = Zoom::Level(zoom);
    }

    /// The zoom of the page and where its top-left corner is.
    fn placement(&self, page: [f32; 2]) -> (f32, [f32; 2]) {
        match self.zoom {
            Zoom::Fit => {
                let [view_width, view_height] = self.size;
                let zoom = ((view_width - 2.0 * MARGIN) / page[0])
                    .min((view_height - 2.0 * MARGIN) / page[1])
                    .clamp(MIN_ZOOM, MAX_ZOOM);
                (
                    zoom,
                    [
                        (view_width - page[0] * zoom) / 2.0,
                        (view_height - page[1] * zoom) / 2.0,
                    ],
                )
            }
            Zoom::Level(level) => (level, self.pan),
        }
    }

    /// The frame a point of the view lies on.
    fn frame_at(&self, at: [f32; 2], packed: Option<&Packed>) -> Option<usize> {
        let packed = packed?;
        let page = current_page(Some(packed), self.page)?;
        let (zoom, origin) = self.placement(page_size(page));
        let in_page = |point: f32, start: f32| (point - start) / zoom;
        let x = in_page(at[0], origin[0]);
        let y = in_page(at[1], origin[1]);
        if x < 0.0 || y < 0.0 || x >= page.width as f32 || y >= page.height as f32 {
            return None;
        }
        let (x, y) = (x as u32, y as u32);
        let hits = || {
            packed
                .frames
                .iter()
                .enumerate()
                .filter(|(_, frame)| frame.page == self.page && holds(frame.region, x, y))
        };
        // Frames never overlap, but their extruded edges do: a pixel belongs to the frame
        // that has something there.
        hits()
            .find(|_| opaque(page, x, y))
            .or_else(|| hits().next())
            .map(|(index, _)| index)
    }

    /// The middle of a frame, in the coordinates of the view; `None` on another page.
    pub fn frame_center(&self, frame: &PackedFrame, packed: &Packed) -> Option<[f32; 2]> {
        let page = current_page(Some(packed), self.page)?;
        let (zoom, origin) = self.placement(page_size(page));
        let [x, y, w, h] = to_view(frame.region, origin, zoom);
        Some([x + w / 2.0, y + h / 2.0])
    }

    pub fn paint(
        &mut self,
        painter: &Painter,
        width: f32,
        height: f32,
        packed: Option<&Packed>,
        selected: &[usize],
        note: &[String],
    ) {
        self.size = [width, height];
        let colors = Colors::read();
        // A zoomed page is far bigger than the view: nothing of it may leak into
        // the widgets around this one.
        painter.clip([0.0, 0.0, width, height]);
        let (Some(packed), Some(page), Some(texture)) = (
            packed,
            packed.and_then(|packed| packed.pages.get(self.page)),
            self.textures.get(self.page).copied(),
        ) else {
            let font = default_font();
            let total = note.len() as f32 * 20.0;
            for (row, line) in note.iter().enumerate() {
                let (line_width, _) = ffi::measure_text(font, 14.0, line);
                painter.text(
                    font,
                    14.0,
                    [
                        (width - line_width) / 2.0,
                        (height - total) / 2.0 + row as f32 * 20.0,
                    ],
                    line,
                    colors.dim,
                );
            }
            painter.unclip();
            return;
        };

        let (zoom, origin) = self.placement(page_size(page));
        let view = [
            origin[0],
            origin[1],
            page.width as f32 * zoom,
            page.height as f32 * zoom,
        ];
        painter.clip(view);
        checkerboard(painter, view, [width, height]);
        painter.image(texture, view, 1.0);
        painter.unclip();
        painter.outline(
            [view[0] - 1.0, view[1] - 1.0, view[2] + 2.0, view[3] + 2.0],
            0.0,
            1.0,
            colors.border,
        );

        let hovered = self.hover.filter(|index| {
            packed
                .frames
                .get(*index)
                .is_some_and(|frame| frame.page == self.page)
        });
        let mut hovered_rect = None;
        for (index, frame) in packed
            .frames
            .iter()
            .enumerate()
            .filter(|(_, frame)| frame.page == self.page)
        {
            let on_view = to_view(frame.region, origin, zoom);
            if Some(index) == hovered {
                hovered_rect = Some(on_view);
                painter.rect(on_view, 0.0, colors.accent.with_alpha(0.18));
                painter.outline(on_view, 0.0, 2.0, colors.accent);
                if frame.trimmed && !frame.rotated {
                    // What the trimming took away, around the frame. The offsets may
                    // pass the page position: the difference can be negative.
                    let PageRect { x, y, .. } = frame.region;
                    painter.dashed_outline(
                        [
                            origin[0] + (x as f32 - frame.source_offset.0 as f32) * zoom,
                            origin[1] + (y as f32 - frame.source_offset.1 as f32) * zoom,
                            frame.source_size.w as f32 * zoom,
                            frame.source_size.h as f32 * zoom,
                        ],
                        1.0,
                        5.0,
                        4.0,
                        Color::WHITE.with_alpha(0.85),
                    );
                }
            } else if selected.contains(&index) {
                painter.outline(on_view, 0.0, 1.5, SELECTED);
            }
            if self.show_frames {
                painter.outline(on_view, 0.0, 1.0, Color::WHITE.with_alpha(0.16));
            }
        }
        if let (Some(frame), Some(on_view)) = (
            hovered.and_then(|index| packed.frames.get(index)),
            hovered_rect,
        ) {
            let peek = self
                .source_peek
                .as_ref()
                .filter(|peek| peek.path == frame.source);
            card(painter, [width, height], on_view, frame, &colors, peek);
        }
        painter.unclip();
    }
}

fn current_page(packed: Option<&Packed>, page: usize) -> Option<&PackedPage> {
    packed.and_then(|packed| packed.pages.get(page))
}

fn page_size(page: &PackedPage) -> [f32; 2] {
    [page.width as f32, page.height as f32]
}

fn to_view(rect: PageRect, origin: [f32; 2], zoom: f32) -> Rect {
    [
        origin[0] + rect.x as f32 * zoom,
        origin[1] + rect.y as f32 * zoom,
        rect.w as f32 * zoom,
        rect.h as f32 * zoom,
    ]
}

fn holds(rect: PageRect, x: u32, y: u32) -> bool {
    x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h
}

fn opaque(page: &PackedPage, x: u32, y: u32) -> bool {
    let alpha = (y * page.width + x) as usize * 4 + 3;
    page.rgba.get(alpha).is_none_or(|alpha| *alpha > 0)
}

/// Transparency, as squares that stay big enough to be seen whatever the zoom.
fn checkerboard(painter: &Painter, [x, y, w, h]: Rect, view: [f32; 2]) {
    let step = (w.max(h) / 64.0).max(8.0);
    let columns = (view[0].min(x + w) - x).max(0.0) / step;
    let rows = (view[1].min(y + h) - y).max(0.0) / step;
    for row in 0..rows.ceil() as usize {
        for column in 0..columns.ceil() as usize {
            let color = if (row + column) % 2 == 0 {
                CHECKER_A
            } else {
                CHECKER_B
            };
            painter.rect(
                [x + column as f32 * step, y + row as f32 * step, step, step],
                0.0,
                color,
            );
        }
    }
}

/// What the pointer is on: the frame's names and numbers, and the frame in its source
/// image. The card stands next to the frame it talks about.
fn card(
    painter: &Painter,
    view: [f32; 2],
    frame_rect: Rect,
    frame: &PackedFrame,
    colors: &Colors,
    peek: Option<&SourcePeek>,
) {
    const WIDTH: f32 = 380.0;
    const PAD: f32 = 12.0;
    const LINE: f32 = 19.0;
    const LABEL: f32 = 96.0;
    const DIAGRAM: f32 = 96.0;

    let mono = unsafe { raven::Rfont_get_monospace() };
    let region = frame.region;
    let mut lines: Vec<(&str, String)> = vec![
        ("source", frame.source.clone()),
        (
            "on the page",
            format!(
                "x {}  y {}  ·  {}×{}",
                region.x, region.y, region.w, region.h
            ),
        ),
    ];
    if frame.rotated {
        lines.push(("rotated", "90° clockwise".to_string()));
    }
    // Only where it differs from what lies on the page.
    if frame.trimmed || frame.rotated {
        lines.push(("size", format!("{}×{}", frame.size.w, frame.size.h)));
    }
    if frame.trimmed {
        lines.push((
            "trimmed from",
            format!(
                "{}×{} at {},{}",
                frame.source_size.w,
                frame.source_size.h,
                frame.source_offset.0,
                frame.source_offset.1
            ),
        ));
    }
    if let Some(animation) = &frame.animation {
        lines.push((
            "animation",
            format!(
                "{}   ·   frame {} of {}   ·   {} ms",
                animation.animation,
                animation.index + 1,
                animation.count,
                number(animation.duration)
            ),
        ));
    }

    let height = PAD * 2.0 + 26.0 + lines.len() as f32 * LINE;
    // Beside the frame, on the side with room for it; near its middle, within the view.
    let [fx, fy, fw, fh] = frame_rect;
    let x = if fx + fw + 16.0 + WIDTH <= view[0] - 8.0 {
        fx + fw + 16.0
    } else {
        (fx - 16.0 - WIDTH).max(8.0)
    };
    let y = ((fy + fh / 2.0 - height / 2.0).max(8.0)).min(view[1] - height - 8.0);
    let card_rect = [x, y, WIDTH, height];
    painter.shadow(card_rect, 10.0, 18.0, Color::BLACK.with_alpha(0.4));
    painter.rect(card_rect, 10.0, colors.panel.with_alpha(0.97));
    painter.outline(card_rect, 10.0, 1.0, colors.border);

    let font = default_font();
    let text_width = WIDTH - PAD * 2.0 - DIAGRAM;
    let title = fit(&frame.name, mono, 14.0, text_width);
    painter.text(mono, 14.0, [x + PAD, y + PAD], &title, colors.text);
    for (row, (label, value)) in lines.iter().enumerate() {
        let at = [x + PAD, y + PAD + 29.0 + row as f32 * LINE];
        painter.text(font, 12.5, at, label, colors.dim);
        let value = fit(value, mono, 12.5, text_width - LABEL);
        painter.text(mono, 12.5, [at[0] + LABEL, at[1]], &value, colors.text);
    }
    let diagram = [x + WIDTH - PAD - DIAGRAM, y + PAD];
    geometry(painter, diagram, DIAGRAM, frame, colors, font, peek);
}

/// The source image, and where the frame's content sits in it.
fn geometry(
    painter: &Painter,
    at: [f32; 2],
    side: f32,
    frame: &PackedFrame,
    colors: &Colors,
    font: Rid,
    peek: Option<&SourcePeek>,
) {
    let (width, height, texture) = match peek {
        Some(peek) => (peek.width as f32, peek.height as f32, Some(peek.texture)),
        None => (frame.source_size.w as f32, frame.source_size.h as f32, None),
    };
    let scale = (side - 22.0) / width.max(height);
    let scale = scale.min(8.0);
    let source = [
        at[0] + (side - width * scale) / 2.0,
        at[1] + (side - 18.0 - height * scale) / 2.0,
        width * scale,
        height * scale,
    ];
    match texture {
        Some(texture) => painter.image(texture, source, 1.0),
        None => {
            // The image is still being decoded: the shape it will take.
            painter.rect(source, 2.0, colors.text.with_alpha(0.06));
            painter.dashed_outline(source, 1.0, 4.0, 3.0, colors.dim);
        }
    }
    let content = [
        source[0] + frame.source_offset.0 as f32 * scale,
        source[1] + frame.source_offset.1 as f32 * scale,
        frame.size.w as f32 * scale,
        frame.size.h as f32 * scale,
    ];
    painter.rect(content, 0.0, colors.accent.with_alpha(0.24));
    painter.outline(content, 0.0, 1.5, colors.accent);
    painter.text(
        font,
        10.5,
        [at[0], at[1] + side - 14.0],
        &format!(
            "source image · {} × {}",
            frame.source_size.w, frame.source_size.h
        ),
        colors.dim,
    );
}

/// `text` cut to `width`, with an ellipsis.
fn fit(text: &str, font: Rid, size: f32, width: f32) -> String {
    if ffi::measure_text(font, size, text).0 <= width {
        return text.to_string();
    }
    let mut kept = text.chars().count();
    loop {
        let cut: String = text.chars().take(kept).collect();
        if kept <= 1 || ffi::measure_text(font, size, &format!("{cut}…")).0 <= width {
            return format!("{cut}…");
        }
        kept -= 1;
    }
}

fn number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value:.1}")
    }
}

fn default_font() -> Rid {
    unsafe { raven::Rfont_get_default() }
}

struct Colors {
    text: Color,
    dim: Color,
    accent: Color,
    border: Color,
    panel: Color,
}

impl Colors {
    fn read() -> Colors {
        Colors {
            text: ffi::theme_color(raven::R_COLOR_TEXT),
            dim: ffi::theme_color(raven::R_COLOR_TEXT_DISABLED),
            accent: ffi::theme_color(raven::R_COLOR_ACCENT),
            border: ffi::theme_color(raven::R_COLOR_BORDER),
            panel: ffi::theme_color(raven::R_COLOR_PANEL),
        }
    }
}
