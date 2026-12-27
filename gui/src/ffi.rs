//! What the C API needs from Rust: closures behind `user_data`, colors as values.

use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};

use raven::{RDropEvent, REvent, RPainter};

pub use raven::{R_INVALID_ID, Rid};

/// RGBA, every channel 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub f32, pub f32, pub f32, pub f32);

impl Color {
    pub const WHITE: Color = Color(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Color = Color(0.0, 0.0, 0.0, 1.0);
    pub const TRANSPARENT: Color = Color(0.0, 0.0, 0.0, 0.0);

    pub fn with_alpha(self, alpha: f32) -> Color {
        Color(self.0, self.1, self.2, alpha)
    }
}

/// x, y, width, height.
pub type Rect = [f32; 4];

/// The brush of a paint callback; it only lives inside it.
#[derive(Clone, Copy)]
pub struct Painter(pub *mut RPainter);

impl Painter {
    pub fn rect(&self, [x, y, w, h]: Rect, radius: f32, Color(r, g, b, a): Color) {
        unsafe { raven::Rdraw_rect(self.0, x, y, w, h, radius, r, g, b, a) }
    }

    /// Drawn just inside the rectangle.
    pub fn outline(
        &self,
        [x, y, w, h]: Rect,
        radius: f32,
        thickness: f32,
        Color(r, g, b, a): Color,
    ) {
        unsafe { raven::Rdraw_rect_outline(self.0, x, y, w, h, radius, thickness, r, g, b, a) }
    }

    pub fn line(&self, from: [f32; 2], to: [f32; 2], thickness: f32, Color(r, g, b, a): Color) {
        unsafe {
            raven::Rdraw_line(
                self.0, from[0], from[1], to[0], to[1], thickness, r, g, b, a,
            )
        }
    }

    pub fn image(&self, texture: Rid, [x, y, w, h]: Rect, alpha: f32) {
        unsafe { raven::Rdraw_image(self.0, texture, x, y, w, h, alpha, alpha, alpha, alpha) }
    }

    /// `at` is the top-left corner of the first line.
    pub fn text(&self, font: Rid, size: f32, at: [f32; 2], text: &str, color: Color) {
        let text = raven::cstr(text);
        let Color(r, g, b, a) = color;
        unsafe { raven::Rdraw_text(self.0, font, size, at[0], at[1], text.as_ptr(), r, g, b, a) }
    }

    /// A soft shadow under a rounded rectangle.
    pub fn shadow(&self, [x, y, w, h]: Rect, radius: f32, blur: f32, Color(r, g, b, a): Color) {
        unsafe { raven::Rdraw_shadow(self.0, x, y, w, h, radius, blur, r, g, b, a) }
    }

    /// Restricts what is drawn until [`Painter::unclip`] to the rectangle.
    pub fn clip(&self, [x, y, w, h]: Rect) {
        unsafe { raven::Rdraw_push_clip_rect(self.0, x, y, w, h) }
    }

    pub fn unclip(&self) {
        unsafe { raven::Rdraw_pop_clip_rect(self.0) }
    }

    /// `on` and `off` are the lengths of a dash and of a gap.
    pub fn dashed_line(
        &self,
        from: [f32; 2],
        to: [f32; 2],
        thickness: f32,
        on: f32,
        off: f32,
        color: Color,
    ) {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let length = dx.hypot(dy);
        if length <= 0.0 {
            return;
        }
        let (ux, uy) = (dx / length, dy / length);
        let mut start = 0.0;
        while start < length {
            let end = (start + on).min(length);
            self.line(
                [from[0] + ux * start, from[1] + uy * start],
                [from[0] + ux * end, from[1] + uy * end],
                thickness,
                color,
            );
            start += on + off;
        }
    }

    /// Drawn just inside the rectangle.
    pub fn dashed_outline(&self, rect: Rect, thickness: f32, on: f32, off: f32, color: Color) {
        let [x, y, w, h] = rect;
        let half = thickness / 2.0;
        let (left, top) = (x + half, y + half);
        let (right, bottom) = (x + w - half, y + h - half);
        self.dashed_line([left, top], [right, top], thickness, on, off, color);
        self.dashed_line([right, top], [right, bottom], thickness, on, off, color);
        self.dashed_line([right, bottom], [left, bottom], thickness, on, off, color);
        self.dashed_line([left, bottom], [left, top], thickness, on, off, color);
    }
}

/// Width and height of a run of text, at scale 1.
pub fn measure_text(font: Rid, size: f32, text: &str) -> (f32, f32) {
    let text = raven::cstr(text);
    let (mut width, mut height) = (0.0f32, 0.0f32);
    unsafe { raven::Rfont_measure_text(font, size, text.as_ptr(), &mut width, &mut height) };
    (width, height)
}

/// Bounds of a widget in its window.
pub fn widget_rect(widget: Rid) -> Rect {
    let (mut x, mut y, mut w, mut h) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    unsafe { raven::Rwidget_get_rect(widget, &mut x, &mut y, &mut w, &mut h) };
    [x, y, w, h]
}

pub fn theme_color(role: raven::RColorRole) -> Color {
    let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    unsafe { raven::Rtheme_get_color(role, &mut r, &mut g, &mut b, &mut a) };
    Color(r, g, b, a)
}

/// The closure a callback was registered with.
///
/// # Safety
/// `user_data` is what [`boxed`] returned for a closure of type `F`.
unsafe fn closure_of<'a, F: ?Sized>(user_data: *mut c_void) -> &'a mut F {
    unsafe { &mut *(user_data as *mut Box<F>) }
}

/// A trait object is a fat pointer: the box around it keeps `user_data` thin.
fn boxed<F: ?Sized>(closure: Box<F>) -> *mut c_void {
    Box::into_raw(Box::new(closure)) as *mut c_void
}

/// # Safety
/// `user_data` is what [`boxed`] returned for an `Option<F>`, and is not used again.
unsafe fn run_once<F: FnOnce()>(user_data: *mut c_void) {
    let holder = unsafe { Box::from_raw(user_data as *mut Box<Option<F>>) };
    let slot = *holder;
    if let Some(closure) = *slot {
        closure();
    }
}

pub fn on_clicked(button: Rid, handler: impl FnMut(Rid) + 'static) {
    unsafe extern "C" fn call(button: Rid, user_data: *mut c_void) {
        unsafe { closure_of::<dyn FnMut(Rid)>(user_data)(button) }
    }
    let handler = Box::new(handler) as Box<dyn FnMut(Rid)>;
    unsafe { raven::Rbutton_set_clicked_callback(button, Some(call), boxed(handler)) }
}

pub fn on_checked(checkbox: Rid, handler: impl FnMut(bool) + 'static) {
    unsafe extern "C" fn call(_: Rid, checked: c_int, user_data: *mut c_void) {
        unsafe { closure_of::<dyn FnMut(bool)>(user_data)(checked != 0) }
    }
    let handler = Box::new(handler) as Box<dyn FnMut(bool)>;
    unsafe { raven::Rcheckbox_set_changed_callback(checkbox, Some(call), boxed(handler)) }
}

pub fn on_number(spin_box: Rid, handler: impl FnMut(f64) + 'static) {
    unsafe extern "C" fn call(_: Rid, value: f64, user_data: *mut c_void) {
        unsafe { closure_of::<dyn FnMut(f64)>(user_data)(value) }
    }
    let handler = Box::new(handler) as Box<dyn FnMut(f64)>;
    unsafe { raven::Rspin_box_set_changed_callback(spin_box, Some(call), boxed(handler)) }
}

pub fn on_selected(combo_box: Rid, handler: impl FnMut(usize) + 'static) {
    unsafe extern "C" fn call(_: Rid, index: c_int, user_data: *mut c_void) {
        if index >= 0 {
            unsafe { closure_of::<dyn FnMut(usize)>(user_data)(index as usize) }
        }
    }
    let handler = Box::new(handler) as Box<dyn FnMut(usize)>;
    unsafe { raven::Rcombo_box_set_changed_callback(combo_box, Some(call), boxed(handler)) }
}

/// Every edit of a text input, not only Enter.
pub fn on_text_changed(input: Rid, handler: impl FnMut(&str) + 'static) {
    unsafe extern "C" fn call(_: Rid, text: *const c_char, user_data: *mut c_void) {
        let text = unsafe { raven::text(text) };
        unsafe { closure_of::<dyn FnMut(&str)>(user_data)(&text) }
    }
    let handler = Box::new(handler) as Box<dyn FnMut(&str)>;
    unsafe { raven::Rtext_input_set_changed_callback(input, Some(call), boxed(handler)) }
}

pub fn on_tree_selection(tree: Rid, handler: impl FnMut(Rid) + 'static) {
    unsafe extern "C" fn call(_: Rid, item: Rid, user_data: *mut c_void) {
        unsafe { closure_of::<dyn FnMut(Rid)>(user_data)(item) }
    }
    let handler = Box::new(handler) as Box<dyn FnMut(Rid)>;
    unsafe { raven::Rtree_view_set_selection_changed_callback(tree, Some(call), boxed(handler)) }
}

/// Right click of the tree: the row under the pointer is selected first; `at` is where
/// the context menu is wanted, in the coordinates of the window.
pub fn on_tree_context(tree: Rid, handler: impl FnMut(Rid, [f32; 2]) + 'static) {
    unsafe extern "C" fn call(_: Rid, item: Rid, x: f32, y: f32, user_data: *mut c_void) {
        unsafe { closure_of::<dyn FnMut(Rid, [f32; 2])>(user_data)(item, [x, y]) }
    }
    let handler = Box::new(handler) as Box<dyn FnMut(Rid, [f32; 2])>;
    unsafe { raven::Rtree_view_set_context_callback(tree, Some(call), boxed(handler)) }
}

/// The selection of a tree item, by hand: it paints without folding anything open.
pub fn tree_item_set_selected(item: Rid, selected: bool) {
    unsafe { raven::Rtree_item_set_selected(item, selected as c_int) };
}

/// Whether the folder of a tree item is open.
pub fn tree_item_expanded(item: Rid) -> bool {
    unsafe { raven::Rtree_item_is_expanded(item) != 0 }
}

/// Opens or folds the folder of a tree item.
pub fn tree_item_set_expanded(item: Rid, expanded: bool) {
    unsafe { raven::Rtree_item_set_expanded(item, expanded as c_int) };
}

pub fn tree_multi_select(tree: Rid) {
    unsafe { raven::Rtree_view_set_multi_select(tree, 1) };
}

/// Every selected row of the tree, top to bottom.
pub fn tree_selection(tree: Rid) -> Vec<Rid> {
    unsafe {
        let count = raven::Rtree_view_get_selection_count(tree);
        (0..count)
            .map(|index| raven::Rtree_view_get_selection(tree, index))
            .collect()
    }
}

pub fn tree_clear_selection(tree: Rid) {
    unsafe { raven::Rtree_view_clear_selection(tree) };
}

/// A menu without a bar: it opens wherever it is wanted, as a context menu.
pub fn menu_create() -> Rid {
    unsafe { raven::Rwidget_create(raven::R_WIDGET_MENU) }
}

pub fn menu_item(menu: Rid, text: &str) -> Rid {
    let text = raven::cstr(text);
    unsafe { raven::Rmenu_add_item(menu, text.as_ptr()) }
}

pub fn menu_separator(menu: Rid) {
    unsafe { raven::Rmenu_add_separator(menu) };
}

/// Shows a shortcut next to an item and makes the keys trigger it.
pub fn menu_item_shortcut(item: Rid, key: raven::RKey, modifiers: u32) {
    unsafe { raven::Rmenu_item_set_shortcut(item, key, modifiers) };
}

pub fn on_menu_item(item: Rid, handler: impl FnMut() + 'static) {
    unsafe extern "C" fn call(_: Rid, user_data: *mut c_void) {
        unsafe { closure_of::<dyn FnMut()>(user_data)() }
    }
    let handler = Box::new(handler) as Box<dyn FnMut()>;
    unsafe { raven::Rmenu_item_set_clicked_callback(item, Some(call), boxed(handler)) }
}

/// A one-line field with a placeholder.
pub fn text_input(placeholder: &str) -> Rid {
    let input = create(raven::R_WIDGET_TEXT_INPUT);
    let placeholder = raven::cstr(placeholder);
    unsafe { raven::Rtext_input_set_placeholder(input, placeholder.as_ptr()) };
    input
}

pub fn menu_open(menu: Rid, window: Rid, at: [f32; 2]) {
    unsafe { raven::Rmenu_open(menu, window, at[0], at[1]) };
}

thread_local! {
    /// What the OK of an input dialog accepted, read right after it closes.
    static DIALOG_TEXT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    /// The result the open input dialog closed with.
    static DIALOG_RESULT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

unsafe extern "C" fn dialog_closed(_: Rid, result: c_int, _: *mut c_void) {
    DIALOG_RESULT.with(|cell| cell.set(result));
}

/// Asks for a line of text: the `title`, a field that starts with `value`, Cancel and OK.
/// OK answers to a click and to Enter in the field; `None` on Cancel and Escape.
pub fn dialog_input(window: Rid, title: &str, value: &str) -> Option<String> {
    let root = create(raven::R_WIDGET_VBOX);
    padding(root, 18.0, 18.0, 18.0, 14.0);
    set_spacing(root, 12.0);
    add(root, label(title));
    let input = text_input("");
    set_text(input, value);
    fill(input, 1.0);
    add(root, input);
    let buttons = create(raven::R_WIDGET_HBOX);
    set_spacing(buttons, 8.0);
    let spacer = create(raven::R_WIDGET_SPACER);
    fill(spacer, 1.0);
    add(buttons, spacer);
    let cancel = flat_button("Cancel");
    let ok = flat_button("OK");
    add(buttons, cancel);
    add(buttons, ok);
    add(root, buttons);

    DIALOG_TEXT.with(|cell| cell.borrow_mut().clear());
    on_clicked(ok, move |_| {
        DIALOG_TEXT.with(|cell| *cell.borrow_mut() = text(input));
        unsafe { raven::Rdialog_close(input, 1) };
    });
    on_clicked(cancel, move |_| unsafe { raven::Rdialog_close(cancel, 0) });
    on_event(input, move |event| {
        if event.type_ == raven::R_EVENT_KEY_DOWN && event.key == raven::R_KEY_ENTER {
            DIALOG_TEXT.with(|cell| *cell.borrow_mut() = text(input));
            unsafe { raven::Rdialog_close(input, 1) };
            return true;
        }
        false
    });
    // The focus goes after the opening: a dialog takes its content over and a widget
    // focused before would keep none. The wait pumps the frames of the application.
    unsafe {
        raven::Rdialog_open(window, root, Some(dialog_closed), std::ptr::null_mut());
        focus(input);
        while raven::Rwindow_has_dialog(window) != 0 {
            raven::Rwait_frame(0.1);
        }
    }
    if DIALOG_RESULT.with(std::cell::Cell::get) != 1 {
        return None;
    }
    let text = DIALOG_TEXT.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
    Some(text).filter(|text| !text.is_empty())
}

pub fn focus(widget: Rid) {
    unsafe { raven::Rwidget_focus(widget) };
}

/// Input events of a widget, before the widget itself; the handler returns `true` to consume one.
pub fn on_event(widget: Rid, handler: impl FnMut(&REvent) -> bool + 'static) {
    unsafe extern "C" fn call(_: Rid, event: *const REvent, user_data: *mut c_void) -> c_int {
        let taken = unsafe { closure_of::<dyn FnMut(&REvent) -> bool>(user_data)(&*event) };
        taken as c_int
    }
    let handler = Box::new(handler) as Box<dyn FnMut(&REvent) -> bool>;
    unsafe { raven::Rwidget_set_event_callback(widget, Some(call), boxed(handler)) }
}

pub fn on_paint(widget: Rid, handler: impl FnMut(&Painter, f32, f32) + 'static) {
    unsafe extern "C" fn call(
        _: Rid,
        painter: *mut RPainter,
        width: f32,
        height: f32,
        user_data: *mut c_void,
    ) {
        unsafe {
            closure_of::<dyn FnMut(&Painter, f32, f32)>(user_data)(&Painter(painter), width, height)
        }
    }
    let handler = Box::new(handler) as Box<dyn FnMut(&Painter, f32, f32)>;
    unsafe { raven::Rcustom_set_paint_callback(widget, Some(call), boxed(handler)) }
}

/// What is dropped on the window.
pub struct Drop {
    /// `false` only for the moment the pointer leaves without dropping.
    pub inside: bool,
    /// Pointer position in the window.
    pub x: f32,
    pub y: f32,
    /// The dropped files and folders; empty until the drop happens.
    pub paths: Vec<String>,
}

/// The handler returns `true` when the drop is taken.
pub fn on_drop(target: Rid, handler: impl FnMut(&Drop) -> bool + 'static) {
    unsafe extern "C" fn call(_: Rid, event: *const RDropEvent, user_data: *mut c_void) -> c_int {
        let event = unsafe { &*event };
        let drop = Drop {
            inside: event.phase != raven::R_DROP_LEAVE,
            x: event.x,
            y: event.y,
            paths: (0..event.path_count)
                .map(|index| unsafe { raven::text(*event.paths.add(index as usize)) })
                .collect(),
        };
        let taken = unsafe { closure_of::<dyn FnMut(&Drop) -> bool>(user_data)(&drop) };
        taken as c_int
    }
    let handler = Box::new(handler) as Box<dyn FnMut(&Drop) -> bool>;
    unsafe { raven::Rwindow_set_drop_callback(target, Some(call), boxed(handler)) }
}

/// The handler returns `false` to keep the window open.
pub fn on_close_requested(window: Rid, handler: impl FnMut() -> bool + 'static) {
    unsafe extern "C" fn call(_: Rid, user_data: *mut c_void) -> c_int {
        let close = unsafe { closure_of::<dyn FnMut() -> bool>(user_data)() };
        close as c_int
    }
    let handler = Box::new(handler) as Box<dyn FnMut() -> bool>;
    unsafe { raven::Rwindow_set_close_callback(window, Some(call), boxed(handler)) }
}

/// A closure that runs once.
type Once = Box<dyn FnOnce()>;

/// Runs `handler` on the UI thread during a later frame.
pub fn post(handler: impl FnOnce() + 'static) {
    let slot: Box<Option<Once>> = Box::new(Some(Box::new(handler)));
    unsafe extern "C" fn call(user_data: *mut c_void) {
        unsafe { run_once::<Once>(user_data) }
    }
    unsafe { raven::Rtask_post(Some(call), boxed(slot)) };
}

/// Runs `handler` on a worker thread; it reaches the UI through [`post`].
pub fn spawn(handler: impl FnOnce() + Send + 'static) {
    type Job = Box<dyn FnOnce() + Send>;
    let slot: Box<Option<Job>> = Box::new(Some(Box::new(handler)));
    unsafe extern "C" fn call(user_data: *mut c_void) {
        unsafe { run_once::<Job>(user_data) }
    }
    unsafe { raven::Rtask_run_async(Some(call), boxed(slot)) };
}

/// Runs `handler` on the UI thread after `seconds`.
pub fn after(seconds: f64, handler: impl FnOnce() + 'static) {
    let slot: Box<Option<Once>> = Box::new(Some(Box::new(handler)));
    unsafe extern "C" fn call(_: Rid, user_data: *mut c_void) {
        unsafe { run_once::<Once>(user_data) }
    }
    unsafe { raven::Rtimer_create(seconds, 0, Some(call), boxed(slot)) };
}

/// Saves the last frame of a window as a PNG.
pub fn capture_png(window: Rid, path: &Path) -> Result<(i32, i32), String> {
    let (mut width, mut height) = (0i32, 0i32);
    let pixels = unsafe { raven::Rwindow_capture(window, &mut width, &mut height) };
    if pixels.is_null() {
        return Err("this backend cannot capture frames".to_string());
    }
    let file = raven::cstr(&path.to_string_lossy());
    let saved = unsafe { raven::Rimage_save_png(file.as_ptr(), pixels, width, height) };
    unsafe { raven::Rpixels_free(pixels) };
    if saved == 0 {
        return Err(format!("cannot write {}", path.display()));
    }
    Ok((width, height))
}

/// Asks for a folder. The dialog runs the frames of the application while it waits.
pub fn pick_folder(window: Rid, title: &str, directory: &Path) -> Option<PathBuf> {
    let title = raven::cstr(title);
    let directory = raven::cstr(&directory.to_string_lossy());
    let desc = raven::RFileDialogDesc {
        parent: window,
        title: title.as_ptr(),
        directory: directory.as_ptr(),
        file_name: std::ptr::null(),
        filters: std::ptr::null(),
        filter_count: 0,
        default_extension: std::ptr::null(),
        flags: 0,
    };
    let path = unsafe { raven::Rfile_dialog_select_folder(&desc) };
    (!path.is_null()).then(|| PathBuf::from(unsafe { raven::text(path) }))
}

/// Asks for files. The dialog runs the frames of the application while it waits.
pub fn pick_files(window: Rid, title: &str, directory: &Path, patterns: &str) -> Vec<PathBuf> {
    let title = raven::cstr(title);
    let directory = raven::cstr(&directory.to_string_lossy());
    let patterns = raven::cstr(patterns);
    let filters = [raven::RFileFilter {
        name: c"Images".as_ptr(),
        patterns: patterns.as_ptr(),
    }];
    let desc = raven::RFileDialogDesc {
        parent: window,
        title: title.as_ptr(),
        directory: directory.as_ptr(),
        file_name: std::ptr::null(),
        filters: filters.as_ptr(),
        filter_count: filters.len() as c_int,
        default_extension: std::ptr::null(),
        flags: raven::R_FILE_DIALOG_MULTIPLE as u32,
    };
    let mut paths = Vec::new();
    unsafe {
        if !raven::Rfile_dialog_open(&desc).is_null() {
            let count = raven::Rfile_dialog_get_result_count();
            paths = (0..count)
                .map(|index| PathBuf::from(raven::text(raven::Rfile_dialog_get_result(index))))
                .collect();
        }
    }
    paths
}

pub fn copy_to_clipboard(text: &str) {
    let text = raven::cstr(text);
    unsafe { raven::Rclipboard_set_text(text.as_ptr()) };
}

pub fn set_switcher(switcher: Rid, index: usize) {
    unsafe { raven::Rswitcher_set_index(switcher, index as c_int) };
}

pub fn label_set_text(label: Rid, text: &str) {
    let text = raven::cstr(text);
    unsafe { raven::Rlabel_set_text(label, text.as_ptr()) };
}

pub fn window_set_title(window: Rid, title: &str) {
    let title = raven::cstr(title);
    unsafe { raven::Rwindow_set_title(window, title.as_ptr()) };
}

// Widgets the GUI builds at run time. The static ones are in `layout::WINDOW_XML`.

pub fn create(kind: raven::RWidgetType) -> Rid {
    unsafe { raven::Rwidget_create(kind) }
}

pub fn add(parent: Rid, child: Rid) -> Rid {
    unsafe { raven::Rwidget_add_child(parent, child) }
}

/// The child takes `share` of the free space along its parent.
pub fn fill(child: Rid, share: f32) {
    unsafe { raven::Rslot_set_fill(child, share) };
}

pub fn padding(child: Rid, left: f32, top: f32, right: f32, bottom: f32) {
    unsafe { raven::Rslot_set_padding(child, left, top, right, bottom) };
}

pub fn valign(child: Rid, align: raven::RVAlign) {
    unsafe { raven::Rslot_set_valign(child, align) };
}

pub fn label(text: &str) -> Rid {
    let label = create(raven::R_WIDGET_LABEL);
    label_set_text(label, text);
    label
}

pub fn button(text: &str) -> Rid {
    let text = raven::cstr(text);
    unsafe { raven::Rbutton_create(text.as_ptr()) }
}

pub fn wrap(label: Rid) {
    unsafe { raven::Rlabel_set_wrap(label, 1) };
}

pub fn set_text_size(label: Rid, size: f32) {
    unsafe { raven::Rlabel_set_text_size(label, size) };
}

pub fn set_opacity(widget: Rid, opacity: f32) {
    unsafe { raven::Rwidget_set_opacity(widget, opacity) };
}

/// Keeps what the user left of the widget out of the state Raven remembers.
pub fn remember_never(widget: Rid) {
    unsafe { raven::Rwidget_set_remember(widget, raven::R_REMEMBER_NEVER) };
}

pub fn set_visible(widget: Rid, visible: bool) {
    let visibility = if visible {
        raven::R_VISIBLE
    } else {
        raven::R_COLLAPSED
    };
    unsafe { raven::Rwidget_set_visibility(widget, visibility) };
}

pub fn set_tooltip(widget: Rid, text: &str) {
    let text = raven::cstr(text);
    unsafe { raven::Rwidget_set_tooltip(widget, text.as_ptr()) };
}

pub fn set_width(widget: Rid, width: f32) {
    unsafe { raven::Rwidget_set_size(widget, width, -1.0) };
}

pub fn is_checked(checkbox: Rid) -> bool {
    let checked = unsafe { raven::Rcheckbox_is_checked(checkbox) };
    checked != 0
}

pub fn set_checked(checkbox: Rid, checked: bool) {
    unsafe { raven::Rcheckbox_set_checked(checkbox, checked as c_int) };
}

pub fn number(spin_box: Rid) -> f64 {
    unsafe { raven::Rspin_box_get_value(spin_box) }
}

pub fn set_number(spin_box: Rid, value: f64) {
    unsafe { raven::Rspin_box_set_value(spin_box, value) };
}

pub fn selection(combo_box: Rid) -> Option<usize> {
    match unsafe { raven::Rcombo_box_get_selected(combo_box) } {
        index if index >= 0 => Some(index as usize),
        _ => None,
    }
}

pub fn set_selection(combo_box: Rid, index: usize) {
    unsafe { raven::Rcombo_box_set_selected(combo_box, index as c_int) };
}

pub fn text(input: Rid) -> String {
    unsafe { raven::text(raven::Rtext_input_get_text(input)) }
}

pub fn set_text(input: Rid, value: &str) {
    let value = raven::cstr(value);
    unsafe { raven::Rtext_input_set_text(input, value.as_ptr()) };
}

pub fn invalidate(widget: Rid) {
    unsafe { raven::Rwidget_invalidate(widget) };
}

/// A built-in icon; it follows the color of the text around it.
pub fn icon(name: &str) -> Rid {
    let name = raven::cstr(name);
    unsafe { raven::Ricon_get(name.as_ptr()) }
}

pub fn tree_clear(tree: Rid) {
    unsafe { raven::Rtree_view_clear_items(tree) };
}

pub fn tree_add(tree: Rid, parent: Rid, text: &str) -> Rid {
    let text = raven::cstr(text);
    unsafe { raven::Rtree_view_add_item(tree, parent, text.as_ptr()) }
}

pub fn tree_expand(item: Rid) {
    unsafe { raven::Rtree_item_set_expanded(item, 1) };
}

pub fn tree_icon(item: Rid, icon: Rid) {
    unsafe { raven::Rtree_item_set_icon(item, icon, 0.0, 0.0, 1.0, 1.0) };
}

/// `None` gives the text back the color of the theme.
pub fn tree_color(item: Rid, color: Option<Color>) {
    let Color(r, g, b, a) = color.unwrap_or(Color(0.0, 0.0, 0.0, 0.0));
    unsafe { raven::Rtree_item_set_text_color(item, r, g, b, a) };
}

pub fn set_spacing(panel: Rid, spacing: f32) {
    unsafe { raven::Rpanel_set_spacing(panel, spacing) };
}

pub fn clear_children(parent: Rid) {
    unsafe { raven::Rwidget_clear_children(parent) };
}

pub fn add_item(combo_box: Rid, text: &str) {
    let text = raven::cstr(text);
    unsafe { raven::Rcombo_box_add_item(combo_box, text.as_ptr()) };
}

/// The text color of the widget, and of what is inside it.
pub fn set_text_color(widget: Rid, Color(r, g, b, a): Color) {
    unsafe { raven::Rwidget_set_color(widget, raven::R_COLOR_TEXT, r, g, b, a) };
}

pub fn flat_button(text: &str) -> Rid {
    let button = button(text);
    unsafe { raven::Rbutton_set_style(button, raven::R_BUTTON_FLAT) };
    button
}
