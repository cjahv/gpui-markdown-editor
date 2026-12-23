use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gpui_markdown_core::{BlockKind, EditorState, ProjectedLine};

use crate::actions::{
    Backspace, Copy, Cut, Delete, DocEnd, DocStart, Down, End, Enter, Find, FindNext, FindPrevious,
    Home, Indent, KEY_CONTEXT, Left, Outdent, Paste, Redo, Right, SelectAll, SelectDown, SelectEnd,
    SelectHome, SelectLeft, SelectRight, SelectUp, SelectWordLeft, SelectWordRight, ToggleBold,
    ToggleCode, ToggleItalic, ToggleStrikethrough, Undo, Up, WordLeft, WordRight,
};
use crate::compat::gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, EntityInputHandler, FocusHandle, Focusable,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta,
    ScrollEvent, SharedString, UTF16Selection, Window, WrappedLine, div, prelude::*, px,
};
use crate::element::{LineShapeCache, MarkdownEditorElement};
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
    pub projected: Rc<ProjectedLine>,
    pub checkbox_bounds: Option<Bounds<Pixels>>,
}

/// Per-block click-pinning state:
/// - `shift_x` (`<= 0`): leftward X expansion into the left margin when newly revealed syntax
///   markers would otherwise push the clicked character right. Rightward compensation is never
///   done via X shift; `resolve_click_index` adjusts the caret index instead.
/// - `resolved_shift_y`: local vertical top-spacer when a previously active block above collapses.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ClickAnchor {
    pub line_index: usize,
    pub buffer_version: u64,
    pub source_offset: usize,
    pub shift_x: Pixels,
    pub target_y: Pixels,
    pub resolved_shift_y: Option<Pixels>,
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
type FindCallback = Box<dyn Fn(&mut Window, &mut App)>;

/// Document search state decoupled from GPUI context for direct unit testing.
#[derive(Default)]
pub(crate) struct SearchState {
    pub query: String,
    pub case_sensitive: bool,
    pub matches: Vec<Range<usize>>,
    pub active_match: Option<usize>,
}

impl SearchState {
    pub(crate) fn set_query(
        &mut self,
        state: &mut EditorState,
        query: impl Into<String>,
        case_sensitive: bool,
    ) -> (usize, bool) {
        self.query = query.into();
        self.case_sensitive = case_sensitive;
        if self.query.is_empty() {
            self.matches.clear();
            self.active_match = None;
            return (0, false);
        }
        self.matches = state.find_matches(&self.query, self.case_sensitive);
        if self.matches.is_empty() {
            self.active_match = None;
            (0, false)
        } else {
            let cursor = state.cursor();
            let idx = self
                .matches
                .iter()
                .position(|r| r.start >= cursor)
                .unwrap_or(0);
            let selected = self.select_match(state, idx);
            (self.matches.len(), selected)
        }
    }

    pub(crate) fn clear(&mut self) -> bool {
        if !self.query.is_empty() || !self.matches.is_empty() {
            self.query.clear();
            self.matches.clear();
            self.active_match = None;
            true
        } else {
            false
        }
    }

    pub(crate) fn next_match(&mut self, state: &mut EditorState) -> Option<usize> {
        if self.matches.is_empty() {
            return None;
        }
        let next_idx = match self.active_match {
            Some(i) => (i + 1) % self.matches.len(),
            None => 0,
        };
        self.select_match(state, next_idx);
        Some(next_idx)
    }

    pub(crate) fn prev_match(&mut self, state: &mut EditorState) -> Option<usize> {
        if self.matches.is_empty() {
            return None;
        }
        let prev_idx = match self.active_match {
            Some(0) | None => self.matches.len() - 1,
            Some(i) => i - 1,
        };
        self.select_match(state, prev_idx);
        Some(prev_idx)
    }

    pub(crate) fn select_match(&mut self, state: &mut EditorState, idx: usize) -> bool {
        if let Some(range) = self.matches.get(idx).cloned() {
            self.active_match = Some(idx);
            state.unmark_text();
            state.set_selection(range.start, range.end);
            true
        } else {
            false
        }
    }

    pub(crate) fn refresh(&mut self, state: &EditorState) {
        if self.query.is_empty() {
            self.matches.clear();
            self.active_match = None;
            return;
        }
        self.matches = state.find_matches(&self.query, self.case_sensitive);
        self.active_match = self
            .active_match
            .and_then(|idx| self.matches.len().checked_sub(1).map(|last| idx.min(last)));
    }
}

/// Single-canvas Live Preview (Typora / Obsidian style) Markdown editor entity.
pub struct MarkdownEditor {
    pub(crate) state: EditorState,
    pub(crate) theme: MarkdownTheme,
    pub(crate) options: EditorOptions,
    pub(crate) placeholder: Option<SharedString>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) scroll_y: Rc<Cell<Pixels>>,
    pub(crate) is_selecting: bool,
    pub(crate) last_layout: Rc<RefCell<Rc<EditorLayoutSnapshot>>>,
    pub(crate) line_cache: Rc<RefCell<LineShapeCache>>,
    pub(crate) click_anchor: Rc<RefCell<Option<ClickAnchor>>>,
    pub(crate) search: SearchState,
    on_change: Option<ChangeCallback>,
    on_link_click: Option<LinkClickCallback>,
    on_find: Option<FindCallback>,
}

impl MarkdownEditor {
    pub fn new(initial_text: impl AsRef<str>, cx: &mut Context<Self>) -> Self {
        Self {
            state: EditorState::new(initial_text.as_ref()),
            theme: MarkdownTheme::light(),
            options: EditorOptions::default(),
            placeholder: None,
            focus_handle: cx.focus_handle(),
            scroll_y: Rc::new(Cell::new(px(0.0))),
            is_selecting: false,
            last_layout: Rc::new(RefCell::new(Rc::new(EditorLayoutSnapshot::default()))),
            line_cache: Rc::new(RefCell::new(LineShapeCache::default())),
            click_anchor: Rc::new(RefCell::new(None)),
            search: SearchState::default(),
            on_change: None,
            on_link_click: None,
            on_find: None,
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

    pub fn with_placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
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

    /// Register a callback invoked when the [`Find`] action (`Cmd+F` / `Ctrl+F`) is triggered.
    ///
    /// Host applications can use this hook to open or focus a search bar styled in their own
    /// design system and drive [`Self::set_search_query`], [`Self::next_search_match`],
    /// [`Self::prev_search_match`], and [`Self::clear_search`].
    ///
    /// When no `on_find` callback is registered, [`Find`] propagates (`cx.propagate()`) so a host
    /// application's outer shortcut or menu handler can still receive it; [`FindNext`]
    /// (`Cmd+G` / `Ctrl+G` / `F3`) and [`FindPrevious`] (`Cmd+Shift+G` / `Ctrl+Shift+G` /
    /// `Shift+F3`) still navigate any active search matches set via [`Self::set_search_query`].
    pub fn on_find(mut self, cb: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_find = Some(Box::new(cb));
        self
    }

    pub fn text(&self) -> String {
        self.state.text()
    }

    pub fn set_text(&mut self, text: impl AsRef<str>, cx: &mut Context<Self>) {
        self.state.set_text(text.as_ref());
        self.scroll_y.set(px(0.0));
        *self.click_anchor.borrow_mut() = None;
        self.line_cache.borrow_mut().clear();
        self.refresh_search_matches();
        cx.notify();
    }

    /// Replace the document text without resetting the current vertical scroll offset.
    pub fn set_text_preserving_scroll(&mut self, text: impl AsRef<str>, cx: &mut Context<Self>) {
        self.state.set_text(text.as_ref());
        *self.click_anchor.borrow_mut() = None;
        self.line_cache.borrow_mut().clear();
        self.refresh_search_matches();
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

    pub fn set_options(&mut self, options: EditorOptions, cx: &mut Context<Self>) {
        self.options = options;
        cx.notify();
    }

    pub fn set_read_only(&mut self, read_only: bool, cx: &mut Context<Self>) {
        if self.options.read_only != read_only {
            self.options.read_only = read_only;
            cx.notify();
        }
    }

    pub fn set_show_line_numbers(&mut self, show: bool, cx: &mut Context<Self>) {
        self.options.show_line_numbers = show;
        cx.notify();
    }

    pub fn placeholder(&self) -> Option<&SharedString> {
        self.placeholder.as_ref()
    }

    pub fn set_placeholder(&mut self, placeholder: Option<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = placeholder;
        cx.notify();
    }

    /// Update the active search query, highlight all matches, and jump to the nearest match.
    /// Returns the total number of matches.
    pub fn set_search_query(
        &mut self,
        query: impl Into<String>,
        case_sensitive: bool,
        cx: &mut Context<Self>,
    ) -> usize {
        let (count, selected) = self
            .search
            .set_query(&mut self.state, query, case_sensitive);
        if selected {
            *self.click_anchor.borrow_mut() = None;
            self.ensure_cursor_visible();
        }
        cx.notify();
        count
    }

    /// Clear the active search query and all search highlights.
    pub fn clear_search(&mut self, cx: &mut Context<Self>) {
        if self.search.clear() {
            cx.notify();
        }
    }

    pub fn search_query(&self) -> &str {
        &self.search.query
    }

    pub fn search_matches(&self) -> &[Range<usize>] {
        &self.search.matches
    }

    pub fn active_search_match(&self) -> Option<usize> {
        self.search.active_match
    }

    /// Jump to the next search match (wrapping around) and return its 0-based index.
    pub fn next_search_match(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        let next_idx = self.search.next_match(&mut self.state)?;
        *self.click_anchor.borrow_mut() = None;
        self.ensure_cursor_visible();
        cx.notify();
        Some(next_idx)
    }

    /// Jump to the previous search match (wrapping around) and return its 0-based index.
    pub fn prev_search_match(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        let prev_idx = self.search.prev_match(&mut self.state)?;
        *self.click_anchor.borrow_mut() = None;
        self.ensure_cursor_visible();
        cx.notify();
        Some(prev_idx)
    }

    fn refresh_search_matches(&mut self) {
        self.search.refresh(&self.state);
    }

    pub fn state(&self) -> &EditorState {
        &self.state
    }

    fn emit_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_search_matches();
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

        let cur_scroll = self.scroll_y.get();
        if top_rel < margin {
            self.scroll_y
                .set((cur_scroll + top_rel - margin).max(px(0.0)));
        } else if bottom_rel > viewport_h - margin {
            let max_scroll = (layout.content_height - viewport_h).max(px(0.0));
            self.scroll_y.set(
                (cur_scroll + (bottom_rel - (viewport_h - margin))).clamp(px(0.0), max_scroll),
            );
        }
    }

    fn clear_click_anchor_if_line_changed(&self) {
        let cur_line = self.state.buffer().byte_to_line(self.state.cursor());
        let mut anchor = self.click_anchor.borrow_mut();
        if let Some(a) = *anchor
            && a.line_index != cur_line
        {
            *anchor = None;
        }
    }

    fn hit_test_source_offset(&self, pos: Point<Pixels>) -> usize {
        let layout = self.last_layout.borrow();
        if layout.lines.is_empty() {
            return 0;
        }

        // Binary-search by monotonic `block_bounds.origin.y + height` in O(log N).
        let idx = layout
            .lines
            .partition_point(|l| l.block_bounds.origin.y + l.block_bounds.size.height < pos.y);
        let line = if idx < layout.lines.len() {
            &layout.lines[idx]
        } else {
            layout.lines.last().unwrap()
        };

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
        let idx = layout
            .lines
            .partition_point(|l| l.block_bounds.origin.y + l.block_bounds.size.height < pos.y);
        if let Some(line) = layout.lines.get(idx)
            && let Some(rect) = line.checkbox_bounds
            && rect.contains(&pos)
        {
            return Some(line.line_index);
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
            self.clear_click_anchor_if_line_changed();
        } else {
            let clicked_line = self.state.buffer().byte_to_line(offset);
            let (pre_was_active, pre_local_y, target_x, target_y, canvas_bounds) = {
                let layout = self.last_layout.borrow();
                let bounds = layout.canvas_bounds;
                if let Some(l) = layout.lines.get(clicked_line) {
                    let disp = l.projected.source_to_display(offset);
                    let rel = l
                        .wrapped_line
                        .as_ref()
                        .and_then(|w| w.position_for_index(disp, l.line_height))
                        .unwrap_or_else(|| Point::new(px(0.0), px(0.0)));
                    let local_y = (event.position.y - l.text_origin.y).max(px(0.0));
                    (
                        l.projected.is_active,
                        local_y,
                        l.text_origin.x + rel.x,
                        l.text_origin.y + rel.y + l.line_height / 2.0,
                        bounds,
                    )
                } else {
                    (false, px(0.0), event.position.x, event.position.y, bounds)
                }
            };

            self.state.set_cursor(offset);
            let (resolved_offset, shift_x) = self.resolve_click_position(
                clicked_line,
                offset,
                event.position.x,
                target_x,
                pre_local_y,
                pre_was_active,
                canvas_bounds,
                window,
            );
            self.state.set_cursor(resolved_offset);
            *self.click_anchor.borrow_mut() = Some(ClickAnchor {
                line_index: clicked_line,
                buffer_version: self.state.buffer().version(),
                source_offset: resolved_offset,
                shift_x,
                target_y,
                resolved_shift_y: None,
            });
        }
        cx.notify();
    }

    /// Resolve horizontal click pinning for the active block:
    /// - Leftward expansion (`delta_x < 0`, e.g. newly revealed inline delimiters pushing the
    ///   clicked character right): compensate with a per-block leftward X shift (`shift_x <= 0`,
    ///   clamped to `min_text_x`). If the left margin saturates, absorb any remainder via index.
    /// - Rightward movement (`delta_x > 0`): never shift the block right; compensate by converging
    ///   the caret's source byte index to the character directly under `click_x`.
    #[allow(clippy::too_many_arguments)]
    fn resolve_click_position(
        &mut self,
        line_idx: usize,
        initial_offset: usize,
        click_x: Pixels,
        target_x: Pixels,
        local_y: Pixels,
        pre_was_active: bool,
        canvas_bounds: Bounds<Pixels>,
        window: &Window,
    ) -> (usize, Pixels) {
        if canvas_bounds.size.width <= px(0.0) {
            return (initial_offset, px(0.0));
        }
        let gutter_width = crate::element::compute_gutter_width(
            self.state.buffer().line_count(),
            self.options.show_line_numbers,
        );
        let text_system = window.text_system().clone();

        let Some(initial_proj) = self.state.project_line(line_idx) else {
            return (initial_offset, px(0.0));
        };
        let initial_geom = crate::element::shape_projected_line(
            &initial_proj,
            canvas_bounds,
            gutter_width,
            &self.theme,
            &text_system,
        );
        let post_disp = initial_proj.source_to_display(initial_offset);
        let post_rel_x = initial_geom
            .wrapped_line
            .as_ref()
            .and_then(|w| w.position_for_index(post_disp, initial_geom.line_height))
            .map(|p| p.x)
            .unwrap_or(px(0.0));
        let natural_x = initial_geom.text_x + post_rel_x;
        let comp = compute_horizontal_click_compensation(
            target_x,
            natural_x,
            initial_geom.text_x,
            initial_geom.min_text_x,
        );
        if comp.needs_index_resolve {
            let resolved = self.resolve_click_index(
                line_idx,
                initial_offset,
                click_x,
                local_y,
                comp.shift_x,
                pre_was_active,
                canvas_bounds,
                gutter_width,
                &text_system,
            );
            (resolved, comp.shift_x)
        } else {
            (initial_offset, comp.shift_x)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_click_index(
        &mut self,
        line_idx: usize,
        initial_offset: usize,
        click_x: Pixels,
        local_y: Pixels,
        shift_x: Pixels,
        pre_was_active: bool,
        canvas_bounds: Bounds<Pixels>,
        gutter_width: Pixels,
        text_system: &crate::compat::gpui::WindowTextSystem,
    ) -> usize {
        let mut current_offset = initial_offset;
        let mut seen = [usize::MAX; 4];
        seen[0] = initial_offset;

        for step in 1..seen.len() {
            let Some(proj) = self.state.project_line(line_idx) else {
                break;
            };
            let geom = crate::element::shape_projected_line(
                &proj,
                canvas_bounds,
                gutter_width,
                &self.theme,
                text_system,
            );
            // Clicking in the left margin / indentation area on a previously folded line keeps
            // the caret at the content start rather than jumping into the hanging block marker.
            if !pre_was_active && click_x < geom.base_content_x {
                break;
            }
            let Some(wrapped) = &geom.wrapped_line else {
                break;
            };
            let effective_text_x = (geom.text_x + shift_x).max(geom.min_text_x);
            let local = Point::new((click_x - effective_text_x).max(px(0.0)), local_y);
            let disp_idx = match wrapped.closest_index_for_position(local, geom.line_height) {
                Ok(i) | Err(i) => i,
            };
            let next_offset = proj.display_to_source(disp_idx);
            if next_offset == current_offset {
                break;
            }

            // Detect 2-cycles on delimiter boundaries so we never oscillate.
            if seen[..step].contains(&next_offset) {
                break;
            }
            seen[step] = next_offset;

            self.state.set_cursor(next_offset);
            let next_display = self.state.project_line(line_idx).map(|p| p.display_text);
            current_offset = next_offset;
            if next_display.as_deref() == Some(proj.display_text.as_str()) {
                break;
            }
        }

        current_offset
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
        self.scroll_y
            .set((self.scroll_y.get() - delta_y).clamp(px(0.0), max_scroll));
        *self.click_anchor.borrow_mut() = None;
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
        self.scroll_y.set(px(0.0));
        *self.click_anchor.borrow_mut() = None;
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

    fn action_find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cb) = &self.on_find {
            cb(window, cx);
        } else {
            cx.propagate();
        }
    }

    fn action_find_next(&mut self, _: &FindNext, _window: &mut Window, cx: &mut Context<Self>) {
        self.next_search_match(cx);
    }

    fn action_find_previous(
        &mut self,
        _: &FindPrevious,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prev_search_match(cx);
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
            .on_action(cx.listener(Self::action_find))
            .on_action(cx.listener(Self::action_find_next))
            .on_action(cx.listener(Self::action_find_previous))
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HorizontalClickCompensation {
    pub shift_x: Pixels,
    pub needs_index_resolve: bool,
}

/// Compute horizontal click compensation for the active block:
/// - Leftward expansion (`delta_x < -0.5`): shift left up to `min_text_x`; only invoke index
///   resolution when the left margin saturates.
/// - Rightward compensation (`delta_x > 0.5`): keep `shift_x = 0` and resolve via caret index.
pub(crate) fn compute_horizontal_click_compensation(
    target_x: Pixels,
    natural_x: Pixels,
    text_x: Pixels,
    min_text_x: Pixels,
) -> HorizontalClickCompensation {
    let delta_x = target_x - natural_x;
    if delta_x < px(-0.5) {
        let max_left_shift = (text_x - min_text_x).max(px(0.0));
        let shift_x = delta_x.max(-max_left_shift);
        let saturated = delta_x < -max_left_shift - px(0.5);
        return HorizontalClickCompensation {
            shift_x,
            needs_index_resolve: saturated,
        };
    }
    if delta_x > px(0.5) {
        return HorizontalClickCompensation {
            shift_x: px(0.0),
            needs_index_resolve: true,
        };
    }
    HorizontalClickCompensation {
        shift_x: px(0.0),
        needs_index_resolve: false,
    }
}

/// Compute per-block vertical top-spacer when a previously active block above collapses.
/// Only inserts downward padding (never negative) and caps at 3 line heights.
pub(crate) fn compute_vertical_click_shift(
    target_y: Pixels,
    actual_y: Pixels,
    line_height: Pixels,
) -> Pixels {
    let delta_y = target_y - actual_y;
    if delta_y > px(0.5) {
        delta_y.min(line_height * 3.0)
    } else {
        px(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leftward_expansion_uses_x_shift_within_margin() {
        let comp = compute_horizontal_click_compensation(
            px(100.0), // pre-click char X
            px(114.0), // post-click char X pushed right by `**`
            px(56.0),  // natural text_x
            px(6.0),   // min_text_x (50px margin available)
        );
        assert_eq!(comp.shift_x, px(-14.0));
        assert!(!comp.needs_index_resolve);
    }

    #[test]
    fn leftward_expansion_clamps_to_min_text_x_and_absorbs_remainder_via_index() {
        let comp = compute_horizontal_click_compensation(
            px(100.0),
            px(170.0), // 70px wider than 50px margin
            px(56.0),
            px(6.0),
        );
        assert_eq!(comp.shift_x, px(-50.0));
        assert!(comp.needs_index_resolve);
    }

    #[test]
    fn rightward_compensation_never_shifts_x_and_uses_index() {
        let comp = compute_horizontal_click_compensation(
            px(120.0),
            px(100.0), // natural_x moved left; would require +20px rightward shift
            px(56.0),
            px(6.0),
        );
        assert_eq!(comp.shift_x, px(0.0));
        assert!(comp.needs_index_resolve);
    }

    #[test]
    fn subpixel_delta_requires_neither_shift_nor_index_change() {
        let comp = compute_horizontal_click_compensation(px(100.0), px(100.2), px(56.0), px(6.0));
        assert_eq!(comp.shift_x, px(0.0));
        assert!(!comp.needs_index_resolve);
    }

    #[test]
    fn vertical_shift_pins_downward_and_clamps_to_three_lines() {
        assert_eq!(
            compute_vertical_click_shift(px(200.0), px(180.0), px(24.0)),
            px(20.0)
        );
        assert_eq!(
            compute_vertical_click_shift(px(200.0), px(100.0), px(24.0)),
            px(72.0)
        );
        assert_eq!(
            compute_vertical_click_shift(px(180.0), px(200.0), px(24.0)),
            px(0.0)
        );
    }

    #[test]
    fn find_actions_are_registered_with_expected_names() {
        use crate::compat::gpui::Action;

        assert_eq!(Find.name(), "markdown_editor::Find");
        assert_eq!(FindNext.name(), "markdown_editor::FindNext");
        assert_eq!(FindPrevious.name(), "markdown_editor::FindPrevious");
    }

    #[test]
    fn search_next_and_prev_cycle_and_update_selection() {
        let mut editor_state = EditorState::new("alpha beta alpha gamma alpha");
        let mut search = SearchState::default();

        // No matches yet: next/prev are no-ops.
        assert_eq!(search.next_match(&mut editor_state), None);
        assert_eq!(search.prev_match(&mut editor_state), None);

        // Place cursor after the first "alpha" so initial selection picks match #1.
        editor_state.set_cursor(6);
        let (count, selected) = search.set_query(&mut editor_state, "alpha", false);
        assert_eq!(count, 3);
        assert!(selected);
        assert_eq!(search.active_match, Some(1));
        assert_eq!(editor_state.selected_text(), "alpha");
        assert_eq!(editor_state.selection().range(), 11..16);

        // FindNext advances to match #2, then wraps to #0.
        assert_eq!(search.next_match(&mut editor_state), Some(2));
        assert_eq!(editor_state.selection().range(), 23..28);
        assert_eq!(search.next_match(&mut editor_state), Some(0));
        assert_eq!(editor_state.selection().range(), 0..5);

        // FindPrevious wraps from #0 back to #2, then steps to #1.
        assert_eq!(search.prev_match(&mut editor_state), Some(2));
        assert_eq!(editor_state.selection().range(), 23..28);
        assert_eq!(search.prev_match(&mut editor_state), Some(1));
        assert_eq!(editor_state.selection().range(), 11..16);
    }

    #[test]
    fn search_refresh_and_clear_keep_active_match_in_bounds() {
        let mut editor_state = EditorState::new("foo bar foo baz foo");
        let mut search = SearchState::default();

        let (count, _) = search.set_query(&mut editor_state, "foo", true);
        assert_eq!(count, 3);
        assert_eq!(search.prev_match(&mut editor_state), Some(2));

        // Removing two occurrences clamps active_match to the last remaining match (0).
        editor_state.set_text("only one foo left");
        search.refresh(&editor_state);
        assert_eq!(search.matches.len(), 1);
        assert_eq!(search.active_match, Some(0));

        // Removing all occurrences clears active_match and makes FindNext/FindPrevious no-ops.
        editor_state.set_text("no match here");
        search.refresh(&editor_state);
        assert!(search.matches.is_empty());
        assert_eq!(search.active_match, None);
        assert_eq!(search.next_match(&mut editor_state), None);
        assert_eq!(search.prev_match(&mut editor_state), None);

        // Clearing resets query and returns true once, then false on repeated clear.
        assert!(search.clear());
        assert!(search.query.is_empty());
        assert!(!search.clear());
    }

    #[test]
    fn search_selection_clears_active_ime_marked_range() {
        let mut editor_state = EditorState::new("hello world hello");
        editor_state.replace_and_mark_text_in_range(Some(0..0), "pre", None);
        assert!(editor_state.marked_range().is_some());

        let mut search = SearchState::default();
        let (count, selected) = search.set_query(&mut editor_state, "hello", false);
        assert_eq!(count, 2);
        assert!(selected);
        assert!(editor_state.marked_range().is_none());
    }
}
