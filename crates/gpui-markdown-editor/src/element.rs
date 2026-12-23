use std::ops::Range;
use std::panic::Location;
use std::rc::Rc;

use gpui_markdown_core::{BlockKind, LineInfo, ProjectedLine, RevealContext, project_line};

use crate::compat::gpui::{
    App, Bounds, Corners, Edges, Element, ElementId, ElementInputHandler, Entity, Font, FontStyle,
    FontWeight, GlobalElementId, InspectorElementId, LayoutId, PaintQuad, Pixels, SharedString,
    StrikethroughStyle, Style, TextAlign, TextRun, UnderlineStyle, Window, WindowTextSystem,
    WrappedLine, fill, point, px, quad, relative, size,
};
use crate::editor::{
    EditorLayoutSnapshot, LaidOutLine, MarkdownEditor, compute_vertical_click_shift,
    is_code_block_line,
};
use crate::theme::MarkdownTheme;

pub(crate) struct MarkdownEditorElement {
    editor: Entity<MarkdownEditor>,
}

impl MarkdownEditorElement {
    pub fn new(editor: Entity<MarkdownEditor>) -> Self {
        Self { editor }
    }
}

#[derive(Clone)]
pub(crate) struct ShapedLineGeometry {
    pub wrapped_line: Option<Rc<WrappedLine>>,
    pub text_x: Pixels,
    pub min_text_x: Pixels,
    pub base_content_x: Pixels,
    pub line_height: Pixels,
    pub top_pad: Pixels,
    pub bottom_pad: Pixels,
    pub text_height: Pixels,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LineRevealKey {
    Inactive,
    Active {
        active_inlines: Vec<usize>,
        ime_rel: Option<Range<usize>>,
    },
}

impl LineRevealKey {
    fn for_line(info: &LineInfo, reveal: &RevealContext) -> Self {
        let is_active = reveal.intersects(&info.range);
        let ime_rel = reveal.marked_range.as_ref().and_then(|m| {
            if m.start < info.range.end && m.end > info.range.start {
                let s = m.start.saturating_sub(info.range.start);
                let e = m.end.saturating_sub(info.range.start).min(info.range.len());
                Some(s..e)
            } else {
                None
            }
        });
        if !is_active && ime_rel.is_none() {
            return Self::Inactive;
        }
        let mut active_inlines = Vec::new();
        for (idx, node) in info.inlines.iter().enumerate() {
            if reveal.intersects(&node.full_range) || reveal.is_sticky(&node.full_range) {
                active_inlines.push(idx);
            }
        }
        Self::Active {
            active_inlines,
            ime_rel,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct LayoutCacheConfig {
    canvas_origin_x_bits: u32,
    canvas_width_bits: u32,
    gutter_width_bits: u32,
    theme: MarkdownTheme,
}

impl LayoutCacheConfig {
    fn from_layout(bounds: Bounds<Pixels>, gutter_width: Pixels, theme: &MarkdownTheme) -> Self {
        Self {
            canvas_origin_x_bits: f32::from(bounds.origin.x).to_bits(),
            canvas_width_bits: f32::from(bounds.size.width).to_bits(),
            gutter_width_bits: f32::from(gutter_width).to_bits(),
            theme: theme.clone(),
        }
    }

    fn matches(&self, bounds: Bounds<Pixels>, gutter_width: Pixels, theme: &MarkdownTheme) -> bool {
        self.canvas_origin_x_bits == f32::from(bounds.origin.x).to_bits()
            && self.canvas_width_bits == f32::from(bounds.size.width).to_bits()
            && self.gutter_width_bits == f32::from(gutter_width).to_bits()
            && self.theme == *theme
    }
}

struct CachedShapedLine {
    reveal_key: LineRevealKey,
    projected: Rc<ProjectedLine>,
    geom: ShapedLineGeometry,
}

/// Per-line projection & text-shaping cache owned by [`MarkdownEditor`].
///
/// - Scrolling reuses 100% of cached line projections and shaped `WrappedLine`s (0 `project_line`,
///   0 `syntect`, 0 CoreText shaping).
/// - Moving the caret re-shapes at most 2 lines (previous active + new active).
/// - Single-line edits invalidate only the edited line and shift byte offsets on later lines
///   in place without cloning `ProjectedLine`.
#[derive(Default)]
pub(crate) struct LineShapeCache {
    buffer_version: u64,
    config: Option<LayoutCacheConfig>,
    entries: Vec<Option<CachedShapedLine>>,
}

impl LineShapeCache {
    pub(crate) fn clear(&mut self) {
        self.config = None;
        self.entries.clear();
    }

    fn prepare(
        &mut self,
        buffer_version: u64,
        line_count: usize,
        last_single_line_edit: Option<(u64, usize, isize)>,
        bounds: Bounds<Pixels>,
        gutter_width: Pixels,
        theme: &MarkdownTheme,
    ) {
        if !self
            .config
            .as_ref()
            .is_some_and(|c| c.matches(bounds, gutter_width, theme))
        {
            self.config = Some(LayoutCacheConfig::from_layout(bounds, gutter_width, theme));
            self.buffer_version = buffer_version;
            self.entries.clear();
            self.entries.resize_with(line_count, || None);
            return;
        }

        if self.buffer_version == buffer_version && self.entries.len() == line_count {
            return;
        }

        if let Some((edit_ver, edited_line, byte_delta)) = last_single_line_edit
            && edit_ver == buffer_version
            && buffer_version == self.buffer_version.wrapping_add(1)
            && self.entries.len() == line_count
            && edited_line < line_count
        {
            self.entries[edited_line] = None;
            if byte_delta != 0 {
                for entry in self.entries[(edited_line + 1)..].iter_mut().flatten() {
                    Rc::make_mut(&mut entry.projected).shift_offsets(byte_delta);
                }
            }
            self.buffer_version = buffer_version;
            return;
        }

        self.buffer_version = buffer_version;
        self.entries.clear();
        self.entries.resize_with(line_count, || None);
    }
}

pub(crate) fn compute_gutter_width(line_count: usize, show_line_numbers: bool) -> Pixels {
    if show_line_numbers {
        let digits = line_count.max(1).to_string().len().max(2);
        px((digits as f32) * 9.5 + 24.0)
    } else {
        px(0.0)
    }
}

pub(crate) fn shape_projected_line(
    projected: &ProjectedLine,
    bounds: Bounds<Pixels>,
    gutter_width: Pixels,
    theme: &MarkdownTheme,
    text_system: &WindowTextSystem,
) -> ShapedLineGeometry {
    let content_left = bounds.origin.x + gutter_width + theme.padding_x;
    let min_text_x = bounds.origin.x + gutter_width + px(6.0);
    let available_width = (bounds.size.width - gutter_width - theme.padding_x * 2.0).max(px(80.0));

    let (font_size, top_pad, bottom_pad, folded_indent) = block_metrics(&projected.block, theme);
    let line_height = font_size * theme.line_height_multiplier;
    let base_content_x = content_left + folded_indent;
    let wrap_width = (available_width - folded_indent).max(px(40.0));

    let (wrapped_line, text_height) = if !projected.display_text.is_empty() {
        let runs = build_text_runs(projected, theme);
        let shaped = text_system
            .shape_text(
                SharedString::from(projected.display_text.clone()),
                font_size,
                &runs,
                Some(wrap_width),
                None,
            )
            .ok()
            .and_then(|mut lines| {
                if lines.is_empty() {
                    None
                } else {
                    Some(Rc::new(lines.remove(0)))
                }
            });
        let h = shaped
            .as_ref()
            .map(|w| w.size(line_height).height.max(line_height))
            .unwrap_or(line_height);
        (shaped, h)
    } else {
        // Keep folded block heights aligned with active `line_height` to avoid vertical
        // jitter when clicking into/out of thematic breaks or code fences.
        let h = match projected.block {
            BlockKind::TableRow {
                is_delimiter: true, ..
            } if !projected.is_active => px(2.0),
            _ => line_height,
        };
        (None, h)
    };

    // Hang block-level markers (`# `, `- `, `1. `, `- [ ] `, `> `) into the left margin when
    // active so block content remains strictly aligned at `base_content_x`.
    let mut text_x = base_content_x;
    if projected.is_active
        && let Some(marker_end) = block_marker_end(&projected.block)
        && let Some(wrapped) = &wrapped_line
    {
        let disp_end = projected.source_to_display(marker_end);
        if let Some(pos) = wrapped.position_for_index(disp_end, line_height) {
            text_x = (base_content_x - pos.x).max(min_text_x);
        }
    }

    ShapedLineGeometry {
        wrapped_line,
        text_x,
        min_text_x,
        base_content_x,
        line_height,
        top_pad,
        bottom_pad,
        text_height,
    }
}

pub(crate) struct PrepaintState {
    layout: Rc<EditorLayoutSnapshot>,
    gutter_width: Pixels,
}

impl Element for MarkdownEditorElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let editor = self.editor.read(cx);
        let theme = editor.theme.clone();
        let options = editor.options.clone();
        let scroll_y = editor.scroll_y.get();
        let buffer = editor.state.buffer();
        let document = editor.state.document();
        let reveal = editor.state.reveal_context();
        let line_count = document.lines.len();
        let cursor_line = buffer.byte_to_line(editor.state.cursor());
        let last_layout = editor.last_layout.clone();
        let line_cache_cell = editor.line_cache.clone();
        let click_anchor_cell = editor.click_anchor.clone();

        // Clear stale click anchor if cursor moved to another line or buffer was edited.
        {
            let mut anchor_guard = click_anchor_cell.borrow_mut();
            if let Some(anchor) = *anchor_guard
                && (anchor.line_index != cursor_line || anchor.buffer_version != buffer.version())
            {
                *anchor_guard = None;
            }
        }

        let gutter_width = compute_gutter_width(line_count, options.show_line_numbers);
        let content_left = bounds.origin.x + gutter_width + theme.padding_x;

        // Release the previous frame's snapshot before `cache.prepare` so cached `Rc<ProjectedLine>`
        // entries have strong count 1 and `Rc::make_mut` shifts offsets in place without cloning.
        *last_layout.borrow_mut() = Rc::new(EditorLayoutSnapshot::default());

        let mut cache = line_cache_cell.borrow_mut();
        cache.prepare(
            buffer.version(),
            line_count,
            editor.state.last_single_line_edit(),
            bounds,
            gutter_width,
            &theme,
        );

        let mut cursor_y = bounds.origin.y + theme.padding_y - scroll_y;
        let mut laid_out = Vec::with_capacity(line_count);
        let text_system = window.text_system().clone();

        for (line_idx, info) in document.lines.iter().enumerate() {
            let reveal_key = LineRevealKey::for_line(info, &reveal);
            let (projected, geom) = if let Some(cached) = &cache.entries[line_idx]
                && cached.reveal_key == reveal_key
            {
                (Rc::clone(&cached.projected), cached.geom.clone())
            } else {
                let projected = Rc::new(project_line(buffer, info, &reveal));
                let geom =
                    shape_projected_line(&projected, bounds, gutter_width, &theme, &text_system);
                cache.entries[line_idx] = Some(CachedShapedLine {
                    reveal_key,
                    projected: Rc::clone(&projected),
                    geom: geom.clone(),
                });
                (projected, geom)
            };
            let block_top = cursor_y;

            // Per-block click pinning:
            // - Horizontal: allow leftward X shift (`shift_x <= 0`, clamped to `min_text_x`) so
            //   newly revealed inline markers expand leftward without pushing the clicked text
            //   right; rightward compensation is handled via caret index in `on_mouse_down`.
            // - Vertical: if a previously active block above collapsed and pulled this block
            //   upward, add a local top spacer only for this block.
            let mut local_shift_x = px(0.0);
            let mut local_shift_y = px(0.0);
            {
                let mut anchor_guard = click_anchor_cell.borrow_mut();
                if let Some(anchor) = anchor_guard.as_mut()
                    && anchor.line_index == projected.line_index
                {
                    local_shift_x = anchor.shift_x.min(px(0.0));
                    let shift_y = if let Some(resolved) = anchor.resolved_shift_y {
                        resolved
                    } else {
                        let disp_offset = projected.source_to_display(anchor.source_offset);
                        let caret_rel_y = geom
                            .wrapped_line
                            .as_ref()
                            .and_then(|w| w.position_for_index(disp_offset, geom.line_height))
                            .map(|p| p.y)
                            .unwrap_or(px(0.0));
                        let actual_y =
                            block_top + geom.top_pad + caret_rel_y + geom.line_height / 2.0;
                        let computed = compute_vertical_click_shift(
                            anchor.target_y,
                            actual_y,
                            geom.line_height,
                        );
                        anchor.resolved_shift_y = Some(computed);
                        computed
                    };
                    local_shift_y = shift_y;
                }
            }

            let block_top = block_top + local_shift_y;
            let text_x = (geom.text_x + local_shift_x).max(geom.min_text_x);
            let text_origin = point(text_x, block_top + geom.top_pad);
            let block_height = geom.top_pad + geom.text_height + geom.bottom_pad;
            let block_bounds = Bounds::new(
                point(bounds.origin.x + gutter_width, block_top),
                size(bounds.size.width - gutter_width, block_height),
            );

            // Compute interactive checkbox rect when task list marker is folded.
            let checkbox_bounds = match projected.block {
                BlockKind::TaskListItem { indent, .. } if !projected.is_active => {
                    let box_size = px(15.0);
                    let box_x = content_left + px((indent as f32) * 8.0) + px(2.0);
                    let box_y = text_origin.y + (geom.line_height - box_size) / 2.0;
                    Some(Bounds::new(point(box_x, box_y), size(box_size, box_size)))
                }
                _ => None,
            };

            laid_out.push(LaidOutLine {
                line_index: projected.line_index,
                block_bounds,
                text_origin,
                line_height: geom.line_height,
                wrapped_line: geom.wrapped_line,
                projected,
                checkbox_bounds,
            });

            cursor_y = block_top + block_height;
        }

        let content_height = (cursor_y - (bounds.origin.y - scroll_y)) + theme.padding_y;

        let snapshot = Rc::new(EditorLayoutSnapshot {
            canvas_bounds: bounds,
            content_height,
            lines: laid_out,
        });
        *last_layout.borrow_mut() = Rc::clone(&snapshot);

        PrepaintState {
            layout: snapshot,
            gutter_width,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.editor.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );

        let (
            theme,
            options,
            placeholder,
            is_empty,
            selection,
            is_focused,
            cursor_line,
            search_matches,
            active_search_match,
        ) = {
            let editor = self.editor.read(cx);
            let sel = editor.state.selection();
            let cur_line = editor.state.buffer().byte_to_line(sel.head);
            (
                editor.theme.clone(),
                editor.options.clone(),
                editor.placeholder.clone(),
                editor.state.buffer().len_bytes() == 0,
                sel,
                focus_handle.is_focused(window),
                cur_line,
                editor.search_matches.clone(),
                editor.active_search_match,
            )
        };

        let content_left = bounds.origin.x + prepaint.gutter_width + theme.padding_x;
        let content_right = bounds.origin.x + bounds.size.width - theme.padding_x;
        let viewport_top = bounds.origin.y;
        let viewport_bottom = bounds.origin.y + bounds.size.height;

        // Paint gutter divider line when line numbers are visible.
        if options.show_line_numbers {
            window.paint_quad(fill(
                Bounds::new(
                    point(
                        bounds.origin.x + prepaint.gutter_width - px(1.0),
                        bounds.origin.y,
                    ),
                    size(px(1.0), bounds.size.height),
                ),
                theme.gutter_border,
            ));
        }

        let sel_range = selection.range();
        let text_system = window.text_system().clone();

        // Jump directly to the first visible line via O(log N) binary search.
        let first_visible = prepaint.layout.lines.partition_point(|l| {
            l.block_bounds.origin.y + l.block_bounds.size.height < viewport_top
        });

        for line in &prepaint.layout.lines[first_visible..] {
            let line_top = line.block_bounds.origin.y;
            if line_top > viewport_bottom {
                break;
            }

            // 1. Active line highlight.
            if options.highlight_active_line
                && is_focused
                && line.line_index == cursor_line
                && selection.is_empty()
                && !is_code_block_line(&line.projected.block)
            {
                window.paint_quad(fill(line.block_bounds, theme.active_line_bg));
            }

            // 2. Code block background container.
            if is_code_block_line(&line.projected.block) {
                let code_rect = Bounds::new(
                    point(content_left - px(12.0), line_top),
                    size(
                        (content_right - content_left + px(24.0)).max(px(40.0)),
                        line.block_bounds.size.height,
                    ),
                );
                let corners = match line.projected.block {
                    BlockKind::CodeFenceStart { .. } => Corners {
                        top_left: px(6.0),
                        top_right: px(6.0),
                        bottom_left: px(0.0),
                        bottom_right: px(0.0),
                    },
                    BlockKind::CodeFenceEnd => Corners {
                        top_left: px(0.0),
                        top_right: px(0.0),
                        bottom_left: px(6.0),
                        bottom_right: px(6.0),
                    },
                    _ => Corners::all(px(0.0)),
                };
                window.paint_quad(PaintQuad {
                    bounds: code_rect,
                    corner_radii: corners,
                    background: theme.code_block_bg.into(),
                    border_widths: Edges::all(px(0.0)),
                    border_color: theme.code_block_border,
                    border_style: Default::default(),
                });

                // Render language pill when opening fence is folded.
                if let BlockKind::CodeFenceStart { ref language } = line.projected.block
                    && !line.projected.is_active
                    && !language.is_empty()
                {
                    let label: SharedString = language.clone().into();
                    let label_run = TextRun {
                        len: label.len(),
                        font: Font {
                            family: theme.mono_font_family.clone(),
                            weight: FontWeight::MEDIUM,
                            ..Default::default()
                        },
                        color: theme.code_block_label,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let shaped = text_system.shape_line(label, px(11.5), &[label_run], None);
                    let _ = shaped.paint(
                        point(content_left, line_top + px(5.0)),
                        px(16.0),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }

            // 3. Block-specific visual decorations (blockquote bars, bullets, checkboxes, HR).
            paint_block_decorations(
                line,
                content_left,
                content_right,
                &theme,
                &text_system,
                window,
                cx,
            );

            // 4. Gutter line number.
            if options.show_line_numbers {
                let num_str: SharedString = format!("{}", line.line_index + 1).into();
                let color = if line.line_index == cursor_line {
                    theme.gutter_active_text
                } else {
                    theme.gutter_text
                };
                let run = TextRun {
                    len: num_str.len(),
                    font: Font {
                        family: theme.mono_font_family.clone(),
                        ..Default::default()
                    },
                    color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = text_system.shape_line(num_str, px(12.0), &[run], None);
                let num_x = bounds.origin.x + prepaint.gutter_width - shaped.width - px(12.0);
                let num_y = line.text_origin.y + (line.line_height - px(16.0)) / 2.0;
                let _ = shaped.paint(
                    point(num_x, num_y),
                    px(16.0),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }

            // 5a. Search match highlights on this line.
            if !search_matches.is_empty() {
                let line_start = line.projected.source_range.start;
                let line_end = line.projected.source_range.end;
                let first_match = search_matches.partition_point(|r| r.end <= line_start);
                for (offset, range) in search_matches[first_match..].iter().enumerate() {
                    if range.start > line_end {
                        break;
                    }
                    let match_idx = first_match + offset;
                    let color = if active_search_match == Some(match_idx) {
                        theme.search_active_match_bg
                    } else {
                        theme.search_match_bg
                    };
                    paint_line_range_highlight(line, range, color, window);
                }
            }

            // 5b. Selection highlight on this line.
            if !sel_range.is_empty()
                && sel_range.start <= line.projected.source_range.end
                && sel_range.end >= line.projected.source_range.start
            {
                paint_line_range_highlight(line, &sel_range, theme.selection, window);
            }

            // 6. Shaped text (inline backgrounds + glyphs) or placeholder when empty.
            if let Some(wrapped) = &line.wrapped_line {
                let _ = wrapped.paint_background(
                    line.text_origin,
                    line.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
                let _ = wrapped.paint(
                    line.text_origin,
                    line.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            } else if is_empty
                && line.line_index == 0
                && let Some(ref placeholder_text) = placeholder
                && !placeholder_text.is_empty()
            {
                let run = TextRun {
                    len: placeholder_text.len(),
                    font: Font {
                        family: theme.font_family.clone(),
                        ..Default::default()
                    },
                    color: theme.muted_text,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = text_system.shape_line(
                    placeholder_text.clone(),
                    theme.base_font_size,
                    &[run],
                    None,
                );
                let _ = shaped.paint(
                    line.text_origin,
                    line.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }

            // 7. Caret on active line when focused.
            if is_focused && selection.is_empty() && line.line_index == cursor_line {
                let disp_cursor = line.projected.source_to_display(selection.head);
                let caret_offset = line
                    .wrapped_line
                    .as_ref()
                    .and_then(|w| w.position_for_index(disp_cursor, line.line_height))
                    .unwrap_or_default();
                let caret_pos = line.text_origin + caret_offset;
                let caret_height = line.line_height * 0.84;
                let caret_y = caret_pos.y + (line.line_height - caret_height) / 2.0;
                window.paint_quad(fill(
                    Bounds::new(point(caret_pos.x, caret_y), size(px(2.0), caret_height)),
                    theme.caret,
                ));
            }
        }
    }
}

pub(crate) fn block_marker_end(block: &BlockKind) -> Option<usize> {
    match block {
        BlockKind::Heading { marker_range, .. }
        | BlockKind::BlockQuote { marker_range, .. }
        | BlockKind::UnorderedListItem { marker_range, .. }
        | BlockKind::OrderedListItem { marker_range, .. }
        | BlockKind::TaskListItem { marker_range, .. } => Some(marker_range.end),
        _ => None,
    }
}

fn block_metrics(block: &BlockKind, theme: &MarkdownTheme) -> (Pixels, Pixels, Pixels, Pixels) {
    match block {
        BlockKind::Heading { level, .. } => {
            let font_size = theme.heading_font_size(*level);
            let top = if *level <= 2 { px(14.0) } else { px(10.0) };
            let bottom = px(6.0);
            (font_size, top, bottom, px(0.0))
        }
        BlockKind::BlockQuote { depth, .. } => {
            let indent = px((*depth as f32) * 16.0);
            (theme.base_font_size, px(3.0), px(3.0), indent)
        }
        BlockKind::UnorderedListItem { indent, .. } => {
            let left = px((*indent as f32) * 8.0 + 22.0);
            (theme.base_font_size, px(2.0), px(2.0), left)
        }
        BlockKind::OrderedListItem { indent, .. } => {
            let left = px((*indent as f32) * 8.0 + 26.0);
            (theme.base_font_size, px(2.0), px(2.0), left)
        }
        BlockKind::TaskListItem { indent, .. } => {
            let left = px((*indent as f32) * 8.0 + 24.0);
            (theme.base_font_size, px(2.0), px(2.0), left)
        }
        BlockKind::ThematicBreak => (theme.base_font_size, px(6.0), px(6.0), px(0.0)),
        BlockKind::CodeFenceStart { .. } => {
            let font_size = theme.base_font_size * 0.88;
            (font_size, px(4.0), px(2.0), px(4.0))
        }
        BlockKind::CodeFenceBody { .. } => {
            let font_size = theme.base_font_size * 0.88;
            (font_size, px(1.0), px(1.0), px(4.0))
        }
        BlockKind::CodeFenceEnd => {
            let font_size = theme.base_font_size * 0.88;
            (font_size, px(2.0), px(6.0), px(4.0))
        }
        BlockKind::TableRow {
            is_delimiter: true, ..
        } => (theme.base_font_size * 0.92, px(0.0), px(0.0), px(0.0)),
        BlockKind::TableRow { .. } => (theme.base_font_size * 0.94, px(5.0), px(5.0), px(8.0)),
        BlockKind::Paragraph => (theme.base_font_size, px(2.0), px(4.0), px(0.0)),
    }
}

fn build_text_runs(projected: &ProjectedLine, theme: &MarkdownTheme) -> Vec<TextRun> {
    // Use optional syntax highlighting for fenced code body lines when no IME preedit is active.
    if let BlockKind::CodeFenceBody { ref language } = projected.block
        && !projected.spans.iter().any(|s| s.style.ime_marked)
        && let Some(hl_spans) =
            crate::highlight::highlight_code_line(language, &projected.display_text, theme.is_dark)
    {
        return hl_spans
            .into_iter()
            .filter(|s| !s.range.is_empty())
            .map(|span| TextRun {
                len: span.range.len(),
                font: Font {
                    family: theme.mono_font_family.clone(),
                    ..Default::default()
                },
                color: span.color,
                background_color: None,
                underline: None,
                strikethrough: None,
            })
            .collect();
    }

    let is_heading = matches!(projected.block, BlockKind::Heading { .. });
    let is_quote = matches!(projected.block, BlockKind::BlockQuote { .. });
    let is_code_line = is_code_block_line(&projected.block);

    projected
        .spans
        .iter()
        .map(|span| {
            let st = &span.style;
            let family = if st.code || is_code_line {
                theme.mono_font_family.clone()
            } else {
                theme.font_family.clone()
            };
            let weight = if st.bold || (is_heading && !st.syntax_marker) {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            };
            let style = if st.italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            };

            let color = if st.syntax_marker {
                theme.syntax_marker
            } else if st.link {
                theme.link
            } else if st.code && !is_code_line {
                theme.inline_code_text
            } else if st.checked_task {
                theme.muted_text
            } else if is_quote {
                theme.blockquote_text
            } else {
                theme.text
            };

            let background_color = if st.code && !is_code_line && !st.syntax_marker {
                Some(theme.inline_code_bg)
            } else {
                None
            };

            let underline = if st.ime_marked {
                Some(UnderlineStyle {
                    thickness: px(1.5),
                    color: Some(theme.caret),
                    wavy: false,
                })
            } else if st.link && !st.syntax_marker {
                Some(UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(theme.link),
                    wavy: false,
                })
            } else {
                None
            };

            let strikethrough = if st.strikethrough && !st.syntax_marker {
                Some(StrikethroughStyle {
                    thickness: px(1.2),
                    color: Some(color),
                })
            } else {
                None
            };

            TextRun {
                len: span.range.len(),
                font: Font {
                    family,
                    weight,
                    style,
                    ..Default::default()
                },
                color,
                background_color,
                underline,
                strikethrough,
            }
        })
        .collect()
}

fn paint_block_decorations(
    line: &LaidOutLine,
    content_left: Pixels,
    content_right: Pixels,
    theme: &MarkdownTheme,
    text_system: &crate::compat::gpui::WindowTextSystem,
    window: &mut Window,
    cx: &mut App,
) {
    match &line.projected.block {
        BlockKind::BlockQuote { depth, .. } => {
            for level in 0..(*depth as usize) {
                let bar_x = content_left + px((level as f32) * 16.0) + px(2.0);
                window.paint_quad(fill(
                    Bounds::new(
                        point(bar_x, line.block_bounds.origin.y + px(2.0)),
                        size(
                            px(3.0),
                            (line.block_bounds.size.height - px(4.0)).max(px(4.0)),
                        ),
                    ),
                    theme.blockquote_bar,
                ));
            }
        }
        BlockKind::UnorderedListItem { indent, .. } if !line.projected.is_active => {
            let dot_size = px(5.5);
            let dot_x = content_left + px((*indent as f32) * 8.0) + px(7.0);
            let dot_y = line.text_origin.y + (line.line_height - dot_size) / 2.0;
            window.paint_quad(quad(
                Bounds::new(point(dot_x, dot_y), size(dot_size, dot_size)),
                Corners::all(dot_size / 2.0),
                theme.list_marker,
                Edges::all(px(0.0)),
                theme.list_marker,
                Default::default(),
            ));
        }
        BlockKind::OrderedListItem { indent, number, .. } if !line.projected.is_active => {
            let label: SharedString = format!("{number}.").into();
            let run = TextRun {
                len: label.len(),
                font: Font {
                    family: theme.font_family.clone(),
                    weight: FontWeight::MEDIUM,
                    ..Default::default()
                },
                color: theme.list_marker,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped = text_system.shape_line(label, theme.base_font_size * 0.92, &[run], None);
            let label_x = content_left + px((*indent as f32) * 8.0) + px(2.0);
            let _ = shaped.paint(
                point(label_x, line.text_origin.y),
                line.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
        BlockKind::TaskListItem { checked, .. } if !line.projected.is_active => {
            if let Some(rect) = line.checkbox_bounds {
                if *checked {
                    window.paint_quad(quad(
                        rect,
                        Corners::all(px(3.5)),
                        theme.checkbox_fill,
                        Edges::all(px(1.0)),
                        theme.checkbox_fill,
                        Default::default(),
                    ));
                    // Draw crisp inner checkmark indicator.
                    let check_str: SharedString = "✓".into();
                    let run = TextRun {
                        len: check_str.len(),
                        font: Font {
                            family: theme.font_family.clone(),
                            weight: FontWeight::BOLD,
                            ..Default::default()
                        },
                        color: theme.checkbox_check,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let shaped = text_system.shape_line(check_str, px(11.0), &[run], None);
                    let cx_pos = rect.origin.x + (rect.size.width - shaped.width) / 2.0;
                    let cy_pos = rect.origin.y + px(0.5);
                    let _ = shaped.paint(
                        point(cx_pos, cy_pos),
                        rect.size.height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                } else {
                    window.paint_quad(quad(
                        rect,
                        Corners::all(px(3.5)),
                        theme.background,
                        Edges::all(px(1.5)),
                        theme.checkbox_border,
                        Default::default(),
                    ));
                }
            }
        }
        BlockKind::ThematicBreak if !line.projected.is_active => {
            let hr_y = line.block_bounds.origin.y + line.block_bounds.size.height / 2.0;
            window.paint_quad(fill(
                Bounds::new(
                    point(content_left, hr_y),
                    size((content_right - content_left).max(px(20.0)), px(1.5)),
                ),
                theme.hr_color,
            ));
        }
        BlockKind::TableRow {
            is_header,
            is_delimiter,
            ..
        } => {
            let row_w = (content_right - content_left).max(px(40.0));
            if *is_header {
                window.paint_quad(fill(
                    Bounds::new(
                        point(content_left, line.block_bounds.origin.y),
                        size(row_w, line.block_bounds.size.height),
                    ),
                    theme.table_header_bg,
                ));
            }
            if !*is_delimiter || !line.projected.is_active {
                let border_y = line.block_bounds.origin.y + line.block_bounds.size.height - px(1.0);
                window.paint_quad(fill(
                    Bounds::new(point(content_left, border_y), size(row_w, px(1.0))),
                    theme.table_border,
                ));
            }
        }
        _ => {}
    }
}

fn paint_line_range_highlight(
    line: &LaidOutLine,
    sel_range: &std::ops::Range<usize>,
    color: crate::compat::gpui::Hsla,
    window: &mut Window,
) {
    let clamped_start = sel_range.start.max(line.projected.source_range.start);
    let clamped_end = sel_range.end.min(line.projected.source_range.end);
    let disp_start = line.projected.source_to_display(clamped_start);
    let disp_end = line.projected.source_to_display(clamped_end);

    if let Some(wrapped) = &line.wrapped_line {
        let start_pos = wrapped
            .position_for_index(disp_start, line.line_height)
            .unwrap_or_default();
        let end_pos = wrapped
            .position_for_index(disp_end, line.line_height)
            .unwrap_or(start_pos);

        if (start_pos.y - end_pos.y).abs() < px(1.0) {
            let width = (end_pos.x - start_pos.x).max(px(6.0));
            window.paint_quad(fill(
                Bounds::new(line.text_origin + start_pos, size(width, line.line_height)),
                color,
            ));
        } else {
            // Multi-visual-row wrapped selection within a single logical line.
            let line_right_x = line.block_bounds.origin.x + line.block_bounds.size.width - px(24.0);
            // First row
            window.paint_quad(fill(
                Bounds::new(
                    line.text_origin + start_pos,
                    size(
                        (line_right_x - (line.text_origin.x + start_pos.x)).max(px(6.0)),
                        line.line_height,
                    ),
                ),
                color,
            ));
            // Middle rows
            let mut y = start_pos.y + line.line_height;
            while y + px(1.0) < end_pos.y {
                window.paint_quad(fill(
                    Bounds::new(
                        point(line.text_origin.x, line.text_origin.y + y),
                        size(
                            (line_right_x - line.text_origin.x).max(px(6.0)),
                            line.line_height,
                        ),
                    ),
                    color,
                ));
                y += line.line_height;
            }
            // Last row
            window.paint_quad(fill(
                Bounds::new(
                    point(line.text_origin.x, line.text_origin.y + end_pos.y),
                    size(end_pos.x.max(px(6.0)), line.line_height),
                ),
                color,
            ));
        }
    } else if sel_range.end > line.projected.source_range.end {
        // Empty line included in a multi-line selection.
        window.paint_quad(fill(
            Bounds::new(line.text_origin, size(px(10.0), line.line_height)),
            color,
        ));
    }
}

#[cfg(test)]
mod tests {
    use gpui_markdown_core::EditorState;

    use super::*;

    fn dummy_geom() -> ShapedLineGeometry {
        ShapedLineGeometry {
            wrapped_line: None,
            text_x: px(56.0),
            min_text_x: px(6.0),
            base_content_x: px(56.0),
            line_height: px(25.6),
            top_pad: px(2.0),
            bottom_pad: px(4.0),
            text_height: px(25.6),
        }
    }

    #[test]
    fn line_cache_invalidates_on_equal_line_count_set_text() {
        let mut state = EditorState::new("hello");
        let theme = MarkdownTheme::light();
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(600.0)));
        let mut cache = LineShapeCache::default();

        cache.prepare(
            state.buffer().version(),
            state.document().lines.len(),
            state.last_single_line_edit(),
            bounds,
            px(0.0),
            &theme,
        );
        cache.entries[0] = Some(CachedShapedLine {
            reveal_key: LineRevealKey::Inactive,
            projected: Rc::new(state.project_line(0).unwrap()),
            geom: dummy_geom(),
        });

        // Calling set_text with the same line count must invalidate cached rows.
        state.set_text("# Hi");
        cache.prepare(
            state.buffer().version(),
            state.document().lines.len(),
            state.last_single_line_edit(),
            bounds,
            px(0.0),
            &theme,
        );
        assert!(cache.entries[0].is_none());
    }

    #[test]
    fn line_cache_shifts_subsequent_lines_in_place_on_single_line_edit() {
        let mut state = EditorState::new("line zero\nline one\nline two");
        let theme = MarkdownTheme::light();
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(600.0)));
        let mut cache = LineShapeCache::default();

        cache.prepare(
            state.buffer().version(),
            state.document().lines.len(),
            state.last_single_line_edit(),
            bounds,
            px(0.0),
            &theme,
        );
        for (i, slot) in cache.entries.iter_mut().enumerate().take(3) {
            *slot = Some(CachedShapedLine {
                reveal_key: LineRevealKey::Inactive,
                projected: Rc::new(state.project_line(i).unwrap()),
                geom: dummy_geom(),
            });
        }
        let ptr_line2_before = Rc::as_ptr(&cache.entries[2].as_ref().unwrap().projected);

        // Single-line edit on line 1 (+3 bytes): line 0 kept, line 1 invalidated, line 2 shifted in place.
        let line1_start = state.buffer().line_byte_range(1).start;
        state.set_cursor(line1_start);
        state.replace_text_in_range(None, "abc");

        cache.prepare(
            state.buffer().version(),
            state.document().lines.len(),
            state.last_single_line_edit(),
            bounds,
            px(0.0),
            &theme,
        );
        assert!(cache.entries[0].is_some());
        assert!(cache.entries[1].is_none());
        let line2 = cache.entries[2].as_ref().unwrap();
        assert_eq!(Rc::as_ptr(&line2.projected), ptr_line2_before);
        assert_eq!(*line2.projected, state.project_line(2).unwrap());
    }
}
