use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_markdown_core::{BlockKind, EditorState, ProjectedLine};

use crate::actions::{
    Backspace, Copy, Cut, Delete, DocEnd, DocStart, Down, End, Enter, Home, Indent, KEY_CONTEXT,
    Left, Outdent, Paste, Redo, Right, SelectAll, SelectDown, SelectEnd, SelectHome, SelectLeft,
    SelectRight, SelectUp, SelectWordLeft, SelectWordRight, ToggleBold, ToggleCode, ToggleItalic,
    ToggleStrikethrough, Undo, Up, WordLeft, WordRight,
};
use crate::compat::gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, EntityInputHandler, FocusHandle, Focusable,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, UTF16Selection, Window, WrappedLine, div, prelude::*, px,
};
use crate::element::MarkdownEditorElement;
use crate::theme::MarkdownTheme;

/// Behavior options for [`MarkdownEditor`].
#[derive(Debug, Clone)]
pub struct EditorOptions {
    pub show_line_numbers: bool,
    pub highlight_active_line: bool,
    pub read_only: bool,
}

impl Default for EditorOptions {
    fn default() -> Self {
        Self {
            show_line_numbers: false,
            highlight_active_line: true,
            read_only: false,
        }
    }
}

/// Geometry snapshot of a single laid-out logical Markdown line.
#[derive(Clone)]
pub(crate) struct LaidOutLine {
    pub line_index: usize,
    pub block_bounds: Bounds<Pixels>,
    pub text_origin: Point<Pixels>,
    pub line_height: Pixels,
    pub wrapped_line: Option<Rc<WrappedLine>>,
    pub projected: ProjectedLine,
    pub checkbox_bounds: Option<Bounds<Pixels>>,
}

/// Geometry snapshot produced during prepaint and shared with mouse/IME handlers.
#[derive(Default)]
pub(crate) struct EditorLayoutSnapshot {
    pub canvas_bounds: Bounds<Pixels>,
    pub content_height: Pixels,
    pub lines: Vec<LaidOutLine>,
}

type ChangeCallback = Box<dyn Fn(&str, &mut Window, &mut App)>;
type LinkClickCallback = Box<dyn Fn(&str, &mut Window, &mut App)>;

/// Single-canvas Live Preview (Typora / Obsidian style) Markdown editor entity.
pub struct MarkdownEditor {
    pub(crate) state: EditorState,
    pub(crate) theme: MarkdownTheme,
    pub(crate) options: EditorOptions,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) scroll_y: Pixels,
    pub(crate) is_selecting: bool,
    pub(crate) last_layout: Rc<RefCell<EditorLayoutSnapshot>>,
    on_change: Option<ChangeCallback>,
    on_link_click: Option<LinkClickCallback>,
}

impl MarkdownEditor {
    pub fn new(initial_text: impl AsRef<str>, cx: &mut Context<Self>) -> Self {
        Self {
            state: EditorState::new(initial_text.as_ref()),
            theme: MarkdownTheme::light(),
            options: EditorOptions::default(),
            focus_handle: cx.focus_handle(),
            scroll_y: px(0.0),
            is_selecting: false,
            last_layout: Rc::new(RefCell::new(EditorLayoutSnapshot::default())),
            on_change: None,
            on_link_click: None,
        }
    }

    pub fn with_theme(mut self, theme: MarkdownTheme) -> Self {
        self.theme = theme;
        self
    }

    pub fn with_options(mut self, options: EditorOptions) -> Self {
        self.options = options;
        self
    }

    pub fn on_change(mut self, cb: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Box::new(cb));
        self
    }

    pub fn on_link_click(mut self, cb: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_link_click = Some(Box::new(cb));
        self
    }

    pub fn text(&self) -> String {
        self.state.text()
    }

    pub fn set_text(&mut self, text: impl AsRef<str>, cx: &mut Context<Self>) {
        self.state.set_text(text.as_ref());
        self.scroll_y = px(0.0);
        cx.notify();
    }

    pub fn theme(&self) -> &MarkdownTheme {
        &self.theme
    }

    pub fn set_theme(&mut self, theme: MarkdownTheme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    pub fn options(&self) -> &EditorOptions {
        &self.options
    }

    pub fn set_show_line_numbers(&mut self, show: bool, cx: &mut Context<Self>) {
        self.options.show_line_numbers = show;
        cx.notify();
    }

    pub fn state(&self) -> &EditorState {
        &self.state
    }

    fn emit_change(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cb) = &self.on_change {
            let text = self.state.text();
            cb(&text, window, cx);
        }
    }

    fn ensure_cursor_visible(&mut self) {
        let layout = self.last_layout.borrow();
        let viewport_h = layout.canvas_bounds.size.height;
        if viewport_h <= px(0.0) {
            return;
        }
        let cursor = self.state.cursor();
        let line_idx = self.state.buffer().byte_to_line(cursor);
        let Some(line) = layout.lines.get(line_idx) else {
            return;
        };
        let top_rel = line.block_bounds.origin.y - layout.canvas_bounds.origin.y;
        let bottom_rel = top_rel + line.block_bounds.size.height;
        let margin = px(28.0);

        if top_rel < margin {
            self.scroll_y = (self.scroll_y + top_rel - margin).max(px(0.0));
        } else if bottom_rel > viewport_h - margin {
            let max_scroll = (layout.content_height - viewport_h).max(px(0.0));
            self.scroll_y =
                (self.scroll_y + (bottom_rel - (viewport_h - margin))).clamp(px(0.0), max_scroll);
        }
    }

    fn hit_test_source_offset(&self, pos: Point<Pixels>) -> usize {
        let layout = self.last_layout.borrow();
        if layout.lines.is_empty() {
            return 0;
        }

        // Find the line whose vertical bounds contain `pos.y`, or nearest top/bottom line.
        let line = layout
            .lines
            .iter()
            .find(|l| {
                pos.y >= l.block_bounds.origin.y
                    && pos.y <= l.block_bounds.origin.y + l.block_bounds.size.height
            })
            .unwrap_or_else(|| {
                if pos.y < layout.lines[0].block_bounds.origin.y {
                    &layout.lines[0]
                } else {
                    layout.lines.last().unwrap()
                }
            });

        if let Some(wrapped) = &line.wrapped_line {
            let local = Point::new(
                (pos.x - line.text_origin.x).max(px(0.0)),
                (pos.y - line.text_origin.y).max(px(0.0)),
            );
            let disp_idx = match wrapped.closest_index_for_position(local, line.line_height) {
                Ok(i) | Err(i) => i,
            };
            line.projected.display_to_source(disp_idx)
        } else {
            line.projected.source_range.start
        }
    }

    fn hit_test_checkbox(&self, pos: Point<Pixels>) -> Option<usize> {
        let layout = self.last_layout.borrow();
        for line in &layout.lines {
            if let Some(rect) = line.checkbox_bounds
                && rect.contains(&pos)
            {
                return Some(line.line_index);
            }
        }
        None
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);

        // Toggle task list checkbox when clicking its painted box.
        if !self.options.read_only
            && let Some(line_idx) = self.hit_test_checkbox(event.position)
            && self.state.toggle_task_at_line(line_idx)
        {
            self.emit_change(window, cx);
            cx.notify();
            return;
        }

        let offset = self.hit_test_source_offset(event.position);

        // Cmd/Ctrl+Click opens links if a callback is registered.
        if event.modifiers.platform || event.modifiers.control {
            let line_idx = self.state.buffer().byte_to_line(offset);
            if let (Some(info), Some(proj)) = (
                self.state.document().lines.get(line_idx),
                self.state.project_line(line_idx),
            ) && let Some(url) = proj.link_url_at(info, offset)
                && let Some(cb) = &self.on_link_click
            {
                cb(url, window, cx);
                return;
            }
        }

        self.is_selecting = true;
        if event.modifiers.shift {
            self.state.select_to(offset);
        } else {
            self.state.set_cursor(offset);
        }
        cx.notify();
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            let offset = self.hit_test_source_offset(event.position);
            self.state.select_to(offset);
            cx.notify();
        }
    }

    fn on_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        self.is_selecting = false;
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let delta_y = match event.delta {
            ScrollDelta::Pixels(p) => p.y,
            ScrollDelta::Lines(l) => px(l.y * 36.0),
        };
        let (content_h, viewport_h) = {
            let layout = self.last_layout.borrow();
            (layout.content_height, layout.canvas_bounds.size.height)
        };
        let max_scroll = (content_h - viewport_h).max(px(0.0));
        self.scroll_y = (self.scroll_y - delta_y).clamp(px(0.0), max_scroll);
        cx.notify();
    }

    // --- Action handlers ---

    fn action_backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.read_only {
            return;
        }
        if self.state.backspace() {
            self.ensure_cursor_visible();
            self.emit_change(window, cx);
            cx.notify();
        }
    }

    fn action_delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.read_only {
            return;
        }
        if self.state.delete() {
            self.ensure_cursor_visible();
            self.emit_change(window, cx);
            cx.notify();
        }
    }

    fn action_enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.read_only {
            return;
        }
        self.state.insert_newline_smart();
        self.ensure_cursor_visible();
        self.emit_change(window, cx);
        cx.notify();
    }

    fn action_indent(&mut self, _: &Indent, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.read_only {
            return;
        }
        self.state.indent_lines();
        self.emit_change(window, cx);
        cx.notify();
    }

    fn action_outdent(&mut self, _: &Outdent, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.read_only {
            return;
        }
        self.state.outdent_lines();
        self.emit_change(window, cx);
        cx.notify();
    }

    fn action_left(&mut self, _: &Left, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_left(false);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_right(&mut self, _: &Right, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_right(false);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_up(&mut self, _: &Up, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_up(false);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_down(&mut self, _: &Down, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_down(false);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_select_left(&mut self, _: &SelectLeft, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_left(true);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_select_right(
        &mut self,
        _: &SelectRight,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.move_right(true);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_select_up(&mut self, _: &SelectUp, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_up(true);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_select_down(&mut self, _: &SelectDown, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_down(true);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_word_left(&mut self, _: &WordLeft, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_word_left(false);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_word_right(&mut self, _: &WordRight, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_word_right(false);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_select_word_left(
        &mut self,
        _: &SelectWordLeft,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.move_word_left(true);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_select_word_right(
        &mut self,
        _: &SelectWordRight,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.move_word_right(true);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_home(&mut self, _: &Home, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_line_start(false);
        cx.notify();
    }

    fn action_end(&mut self, _: &End, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_line_end(false);
        cx.notify();
    }

    fn action_select_home(&mut self, _: &SelectHome, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_line_start(true);
        cx.notify();
    }

    fn action_select_end(&mut self, _: &SelectEnd, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_line_end(true);
        cx.notify();
    }

    fn action_doc_start(&mut self, _: &DocStart, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_doc_start(false);
        self.scroll_y = px(0.0);
        cx.notify();
    }

    fn action_doc_end(&mut self, _: &DocEnd, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.move_doc_end(false);
        self.ensure_cursor_visible();
        cx.notify();
    }

    fn action_select_all(&mut self, _: &SelectAll, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.select_all();
        cx.notify();
    }

    fn action_copy(&mut self, _: &Copy, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.selection().is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.state.selected_text()));
        }
    }

    fn action_cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.selection().is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.state.selected_text()));
            if !self.options.read_only {
                self.state.replace_text_in_range(None, "");
                self.emit_change(window, cx);
                cx.notify();
            }
        }
    }

    fn action_paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.read_only {
            return;
        }
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let normalized = text.replace("\r\n", "\n");
            self.state.replace_text_in_range(None, &normalized);
            self.ensure_cursor_visible();
            self.emit_change(window, cx);
            cx.notify();
        }
    }

    fn action_undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.read_only {
            return;
        }
        if self.state.undo() {
            self.ensure_cursor_visible();
            self.emit_change(window, cx);
            cx.notify();
        }
    }

    fn action_redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.options.read_only {
            return;
        }
        if self.state.redo() {
            self.ensure_cursor_visible();
            self.emit_change(window, cx);
            cx.notify();
        }
    }

    fn action_toggle_bold(&mut self, _: &ToggleBold, window: &mut Window, cx: &mut Context<Self>) {
        if !self.options.read_only {
            self.state.wrap_selection("**", "**");
            self.emit_change(window, cx);
            cx.notify();
        }
    }

    fn action_toggle_italic(
        &mut self,
        _: &ToggleItalic,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.options.read_only {
            self.state.wrap_selection("*", "*");
            self.emit_change(window, cx);
            cx.notify();
        }
    }

    fn action_toggle_code(&mut self, _: &ToggleCode, window: &mut Window, cx: &mut Context<Self>) {
        if !self.options.read_only {
            self.state.wrap_selection("`", "`");
            self.emit_change(window, cx);
            cx.notify();
        }
    }

    fn action_toggle_strikethrough(
        &mut self,
        _: &ToggleStrikethrough,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.options.read_only {
            self.state.wrap_selection("~~", "~~");
            self.emit_change(window, cx);
            cx.notify();
        }
    }
}

impl Focusable for MarkdownEditor {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EntityInputHandler for MarkdownEditor {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range_utf8 = self.state.buffer().range_utf16_to_byte(range_utf16);
        adjusted_range.replace(self.state.buffer().range_byte_to_utf16(range_utf8.clone()));
        Some(self.state.buffer().slice_bytes(range_utf8))
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let sel = self.state.selection();
        Some(UTF16Selection {
            range: self.state.buffer().range_byte_to_utf16(sel.range()),
            reversed: sel.is_reversed(),
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.state
            .marked_range()
            .map(|r| self.state.buffer().range_byte_to_utf16(r))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.unmark_text();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.options.read_only {
            return;
        }
        let range_utf8 = range_utf16.map(|r| self.state.buffer().range_utf16_to_byte(r));
        self.state.replace_text_in_range(range_utf8, new_text);
        self.ensure_cursor_visible();
        self.emit_change(window, cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.options.read_only {
            return;
        }
        let range_utf8 = range_utf16.map(|r| self.state.buffer().range_utf16_to_byte(r));
        self.state
            .replace_and_mark_text_in_range(range_utf8, new_text, new_selected_range_utf16);
        self.ensure_cursor_visible();
        self.emit_change(window, cx);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range_utf8 = self.state.buffer().range_utf16_to_byte(range_utf16);
        let line_idx = self.state.buffer().byte_to_line(range_utf8.start);
        let layout = self.last_layout.borrow();
        let line = layout.lines.get(line_idx)?;
        let disp_start = line.projected.source_to_display(range_utf8.start);
        let disp_end = line.projected.source_to_display(range_utf8.end);

        let (start_pt, end_pt) = if let Some(wrapped) = &line.wrapped_line {
            let s = wrapped
                .position_for_index(disp_start, line.line_height)
                .unwrap_or_default();
            let e = wrapped
                .position_for_index(disp_end, line.line_height)
                .unwrap_or(s);
            (line.text_origin + s, line.text_origin + e)
        } else {
            (line.text_origin, line.text_origin)
        };

        let width = (end_pt.x - start_pt.x).max(px(2.0));
        let origin = Point::new(
            start_pt
                .x
                .clamp(bounds.origin.x, bounds.origin.x + bounds.size.width),
            start_pt
                .y
                .clamp(bounds.origin.y, bounds.origin.y + bounds.size.height),
        );
        Some(Bounds::new(
            origin,
            crate::compat::gpui::size(width, line.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let src = self.hit_test_source_offset(point);
        Some(self.state.buffer().byte_to_utf16(src))
    }
}

impl Render for MarkdownEditor {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = self.theme.background;
        let is_code_or_text = CursorStyle::IBeam;

        div()
            .id("gpui-markdown-editor")
            .key_context(KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .cursor(is_code_or_text)
            .bg(bg)
            .size_full()
            .overflow_hidden()
            .on_action(cx.listener(Self::action_backspace))
            .on_action(cx.listener(Self::action_delete))
            .on_action(cx.listener(Self::action_enter))
            .on_action(cx.listener(Self::action_indent))
            .on_action(cx.listener(Self::action_outdent))
            .on_action(cx.listener(Self::action_left))
            .on_action(cx.listener(Self::action_right))
            .on_action(cx.listener(Self::action_up))
            .on_action(cx.listener(Self::action_down))
            .on_action(cx.listener(Self::action_select_left))
            .on_action(cx.listener(Self::action_select_right))
            .on_action(cx.listener(Self::action_select_up))
            .on_action(cx.listener(Self::action_select_down))
            .on_action(cx.listener(Self::action_word_left))
            .on_action(cx.listener(Self::action_word_right))
            .on_action(cx.listener(Self::action_select_word_left))
            .on_action(cx.listener(Self::action_select_word_right))
            .on_action(cx.listener(Self::action_home))
            .on_action(cx.listener(Self::action_end))
            .on_action(cx.listener(Self::action_select_home))
            .on_action(cx.listener(Self::action_select_end))
            .on_action(cx.listener(Self::action_doc_start))
            .on_action(cx.listener(Self::action_doc_end))
            .on_action(cx.listener(Self::action_select_all))
            .on_action(cx.listener(Self::action_copy))
            .on_action(cx.listener(Self::action_cut))
            .on_action(cx.listener(Self::action_paste))
            .on_action(cx.listener(Self::action_undo))
            .on_action(cx.listener(Self::action_redo))
            .on_action(cx.listener(Self::action_toggle_bold))
            .on_action(cx.listener(Self::action_toggle_italic))
            .on_action(cx.listener(Self::action_toggle_code))
            .on_action(cx.listener(Self::action_toggle_strikethrough))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(MarkdownEditorElement::new(cx.entity()))
    }
}

pub(crate) fn is_code_block_line(block: &BlockKind) -> bool {
    matches!(
        block,
        BlockKind::CodeFenceStart { .. }
            | BlockKind::CodeFenceBody { .. }
            | BlockKind::CodeFenceEnd
    )
}
