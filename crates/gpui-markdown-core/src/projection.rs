use std::ops::Range;

use crate::buffer::TextBuffer;
use crate::parser::{BlockKind, InlineKind, LineInfo};

/// Context used to decide which Markdown syntax delimiters should be revealed vs folded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealContext {
    /// Active caret byte offset in the source buffer.
    pub cursor: usize,
    /// Active selection byte range in the source buffer (may be empty).
    pub selection: Range<usize>,
    /// Active IME marked (preedit) byte range in the source buffer, if any.
    pub marked_range: Option<Range<usize>>,
    /// Inline node `full_range`s on the active line kept revealed so preceding expanded
    /// elements do not collapse and shift text left when clicking after them.
    pub sticky_ranges: Vec<Range<usize>>,
}

impl RevealContext {
    pub fn intersects(&self, range: &Range<usize>) -> bool {
        if self.cursor >= range.start && self.cursor <= range.end {
            return true;
        }
        if !self.selection.is_empty()
            && self.selection.start <= range.end
            && self.selection.end >= range.start
        {
            return true;
        }
        if let Some(marked) = &self.marked_range
            && marked.start <= range.end
            && marked.end >= range.start
        {
            return true;
        }
        false
    }

    pub fn is_sticky(&self, range: &Range<usize>) -> bool {
        self.sticky_ranges.contains(range)
    }
}

/// Visual styling flags for a contiguous span of projected display text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub code: bool,
    pub link: bool,
    pub syntax_marker: bool,
    pub ime_marked: bool,
    pub checked_task: bool,
}

/// A styled slice within `ProjectedLine::display_text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledSpan {
    pub range: Range<usize>,
    pub style: InlineStyle,
}

/// Mapping between a source byte slice and a display byte slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionSegment {
    pub source_range: Range<usize>,
    pub display_range: Range<usize>,
    pub hidden: bool,
}

/// Result of projecting a single Markdown source line into Live Preview display form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedLine {
    pub line_index: usize,
    pub source_range: Range<usize>,
    pub block: BlockKind,
    /// True when the cursor/selection/IME is currently on this line.
    pub is_active: bool,
    /// The visible text to shape and paint.
    pub display_text: String,
    /// Contiguous styled runs covering `0..display_text.len()`.
    pub spans: Vec<StyledSpan>,
    /// Ordered segments covering `source_range` for bidirectional coordinate mapping.
    pub segments: Vec<ProjectionSegment>,
}

impl ProjectedLine {
    /// Map a document-absolute source byte offset to a byte offset in `display_text`.
    pub fn source_to_display(&self, source_byte: usize) -> usize {
        if source_byte <= self.source_range.start {
            return 0;
        }
        if source_byte >= self.source_range.end {
            return self.display_text.len();
        }
        for seg in &self.segments {
            if source_byte >= seg.source_range.start && source_byte <= seg.source_range.end {
                if seg.hidden {
                    return seg.display_range.start;
                }
                let delta = source_byte - seg.source_range.start;
                return (seg.display_range.start + delta).min(seg.display_range.end);
            }
        }
        self.display_text.len()
    }

    /// Map a byte offset in `display_text` back to a document-absolute source byte offset.
    pub fn display_to_source(&self, display_byte: usize) -> usize {
        let display_byte = display_byte.min(self.display_text.len());
        if self.segments.is_empty() {
            return self.source_range.start;
        }
        // Prefer half-open visible segments `[start, end)` so clicking the start of a styled
        // span lands inside the span (after its folded opening delimiter) and reveals it.
        let mut last_visible_end = None;
        for seg in &self.segments {
            if seg.hidden {
                continue;
            }
            if display_byte >= seg.display_range.start && display_byte < seg.display_range.end {
                let delta = display_byte - seg.display_range.start;
                return (seg.source_range.start + delta).min(seg.source_range.end);
            }
            if display_byte == seg.display_range.end {
                last_visible_end = Some(seg.source_range.end);
            }
        }
        if let Some(end) = last_visible_end {
            return end;
        }
        // Fallback if entire line is hidden (e.g. folded thematic break).
        self.source_range.start
    }

    /// Find link URL at a document-absolute source byte offset, if any.
    pub fn link_url_at<'a>(&self, info: &'a LineInfo, source_byte: usize) -> Option<&'a str> {
        for node in &info.inlines {
            if let InlineKind::Link { url } = &node.kind
                && source_byte >= node.full_range.start
                && source_byte <= node.full_range.end
            {
                return Some(url.as_str());
            }
        }
        None
    }

    /// Shift all document-absolute source byte offsets in this projected line by `delta`.
    /// Used when an earlier line was edited without changing this line's text or display spans.
    pub fn shift_offsets(&mut self, delta: isize) {
        if delta == 0 {
            return;
        }
        let shift = |v: usize| v.saturating_add_signed(delta);
        self.source_range.start = shift(self.source_range.start);
        self.source_range.end = shift(self.source_range.end);
        match &mut self.block {
            BlockKind::Heading { marker_range, .. }
            | BlockKind::BlockQuote { marker_range, .. }
            | BlockKind::UnorderedListItem { marker_range, .. }
            | BlockKind::OrderedListItem { marker_range, .. } => {
                marker_range.start = shift(marker_range.start);
                marker_range.end = shift(marker_range.end);
            }
            BlockKind::TaskListItem {
                marker_range,
                checkbox_char_offset,
                ..
            } => {
                marker_range.start = shift(marker_range.start);
                marker_range.end = shift(marker_range.end);
                *checkbox_char_offset = shift(*checkbox_char_offset);
            }
            BlockKind::TableRow { cells, .. } => {
                for cell in cells {
                    cell.start = shift(cell.start);
                    cell.end = shift(cell.end);
                }
            }
            BlockKind::Paragraph
            | BlockKind::ThematicBreak
            | BlockKind::CodeFenceStart { .. }
            | BlockKind::CodeFenceBody { .. }
            | BlockKind::CodeFenceEnd => {}
        }
        for seg in &mut self.segments {
            seg.source_range.start = shift(seg.source_range.start);
            seg.source_range.end = shift(seg.source_range.end);
        }
    }
}

/// Project a parsed line into its Live Preview visual representation.
pub fn project_line(buffer: &TextBuffer, info: &LineInfo, reveal: &RevealContext) -> ProjectedLine {
    let source_range = info.range.clone();
    let line_text = buffer.slice_bytes(source_range.clone());
    let is_active = reveal.intersects(&source_range);

    let line_len = line_text.len();
    if line_len == 0 {
        return ProjectedLine {
            line_index: info.line_index,
            source_range,
            block: info.block.clone(),
            is_active,
            display_text: String::new(),
            spans: Vec::new(),
            segments: Vec::new(),
        };
    }

    // Zero-allocation fast path for plain paragraphs and code-block body lines without IME preedit.
    let has_ime_overlap = reveal
        .marked_range
        .as_ref()
        .is_some_and(|m| m.start < source_range.end && m.end > source_range.start);
    if !has_ime_overlap {
        match &info.block {
            BlockKind::Paragraph if info.inlines.is_empty() => {
                return ProjectedLine {
                    line_index: info.line_index,
                    source_range: source_range.clone(),
                    block: BlockKind::Paragraph,
                    is_active,
                    display_text: line_text,
                    spans: vec![StyledSpan {
                        range: 0..line_len,
                        style: InlineStyle::default(),
                    }],
                    segments: vec![ProjectionSegment {
                        source_range,
                        display_range: 0..line_len,
                        hidden: false,
                    }],
                };
            }
            BlockKind::CodeFenceBody { .. } => {
                return ProjectedLine {
                    line_index: info.line_index,
                    source_range: source_range.clone(),
                    block: info.block.clone(),
                    is_active,
                    display_text: line_text,
                    spans: vec![StyledSpan {
                        range: 0..line_len,
                        style: InlineStyle {
                            code: true,
                            ..InlineStyle::default()
                        },
                    }],
                    segments: vec![ProjectionSegment {
                        source_range,
                        display_range: 0..line_len,
                        hidden: false,
                    }],
                };
            }
            _ => {}
        }
    }

    // Per-byte classification relative to `source_range.start`.
    let mut hidden = vec![false; line_len];
    let mut styles = vec![InlineStyle::default(); line_len];

    let base = source_range.start;

    // 1. Block-level marker folding / syntax styling.
    match &info.block {
        BlockKind::Heading { marker_range, .. }
        | BlockKind::BlockQuote { marker_range, .. }
        | BlockKind::UnorderedListItem { marker_range, .. }
        | BlockKind::OrderedListItem { marker_range, .. } => {
            let rel_start = marker_range.start.saturating_sub(base).min(line_len);
            let rel_end = marker_range.end.saturating_sub(base).min(line_len);
            for i in rel_start..rel_end {
                if is_active {
                    styles[i].syntax_marker = true;
                } else {
                    hidden[i] = true;
                }
            }
        }
        BlockKind::TaskListItem {
            marker_range,
            checked,
            ..
        } => {
            let rel_start = marker_range.start.saturating_sub(base).min(line_len);
            let rel_end = marker_range.end.saturating_sub(base).min(line_len);
            for i in rel_start..rel_end {
                if is_active {
                    styles[i].syntax_marker = true;
                } else {
                    hidden[i] = true;
                }
            }
            if *checked {
                for style in &mut styles[rel_end..] {
                    style.checked_task = true;
                    style.strikethrough = true;
                }
            }
        }
        BlockKind::ThematicBreak => {
            for i in 0..line_len {
                if is_active {
                    styles[i].syntax_marker = true;
                } else {
                    hidden[i] = true;
                }
            }
        }
        BlockKind::CodeFenceStart { .. } | BlockKind::CodeFenceEnd => {
            for i in 0..line_len {
                if is_active {
                    styles[i].syntax_marker = true;
                } else {
                    hidden[i] = true;
                }
            }
        }
        BlockKind::CodeFenceBody { .. } => {
            for style in &mut styles {
                style.code = true;
            }
        }
        BlockKind::Paragraph => {}
        BlockKind::TableRow {
            is_header,
            is_delimiter,
            ..
        } => {
            if *is_delimiter {
                for i in 0..line_len {
                    if is_active {
                        styles[i].syntax_marker = true;
                    } else {
                        hidden[i] = true;
                    }
                }
            } else {
                for (i, b) in line_text.bytes().enumerate() {
                    if b == b'|' {
                        styles[i].syntax_marker = true;
                    }
                }
                let _ = is_header;
            }
        }
    }

    // 2. Inline syntax nodes.
    for node in &info.inlines {
        let node_active = reveal.intersects(&node.full_range) || reveal.is_sticky(&node.full_range);
        let full_start = node.full_range.start.saturating_sub(base).min(line_len);
        let full_end = node.full_range.end.saturating_sub(base).min(line_len);
        let open_start = node.open_delim.start.saturating_sub(base).min(line_len);
        let open_end = node.open_delim.end.saturating_sub(base).min(line_len);
        let close_start = node.close_delim.start.saturating_sub(base).min(line_len);
        let close_end = node.close_delim.end.saturating_sub(base).min(line_len);

        // Apply semantic style to content bytes.
        for style in &mut styles[open_end..close_start] {
            match &node.kind {
                InlineKind::Strong => style.bold = true,
                InlineKind::Emphasis => style.italic = true,
                InlineKind::Strikethrough => style.strikethrough = true,
                InlineKind::Code => style.code = true,
                InlineKind::Link { .. } => style.link = true,
            }
        }

        // Reveal or fold delimiters.
        for i in (open_start..open_end).chain(close_start..close_end) {
            if i >= full_start && i < full_end {
                if node_active {
                    styles[i].syntax_marker = true;
                } else {
                    hidden[i] = true;
                }
            }
        }
    }

    // 2.5 Header rows: bold every byte that is not a syntax marker (e.g. `|`).
    if let BlockKind::TableRow {
        is_header: true,
        is_delimiter: false,
        ..
    } = &info.block
    {
        for style in &mut styles {
            if !style.syntax_marker {
                style.bold = true;
            }
        }
    }

    // 3. IME marked (preedit) range underline.
    if let Some(marked) = &reveal.marked_range
        && marked.start < source_range.end
        && marked.end > source_range.start
    {
        let m_start = marked.start.saturating_sub(base).min(line_len);
        let m_end = marked.end.saturating_sub(base).min(line_len);
        for style in &mut styles[m_start..m_end] {
            style.ime_marked = true;
        }
    }

    // 4. Build display_text, segments, and coalesced StyledSpans along UTF-8 char boundaries.
    let mut display_text = String::with_capacity(line_len);
    let mut segments: Vec<ProjectionSegment> = Vec::new();
    let mut spans: Vec<StyledSpan> = Vec::new();

    for (rel_idx, ch) in line_text.char_indices() {
        let ch_len = ch.len_utf8();
        let is_hidden = hidden[rel_idx];
        let src_start = base + rel_idx;
        let src_end = src_start + ch_len;
        let disp_start = display_text.len();

        if !is_hidden {
            display_text.push(ch);
            let disp_end = display_text.len();
            let style = styles[rel_idx].clone();

            if let Some(last_span) = spans.last_mut() {
                if last_span.style == style && last_span.range.end == disp_start {
                    last_span.range.end = disp_end;
                } else {
                    spans.push(StyledSpan {
                        range: disp_start..disp_end,
                        style,
                    });
                }
            } else {
                spans.push(StyledSpan {
                    range: disp_start..disp_end,
                    style,
                });
            }

            if let Some(last_seg) = segments.last_mut() {
                if !last_seg.hidden && last_seg.source_range.end == src_start {
                    last_seg.source_range.end = src_end;
                    last_seg.display_range.end = disp_end;
                } else {
                    segments.push(ProjectionSegment {
                        source_range: src_start..src_end,
                        display_range: disp_start..disp_end,
                        hidden: false,
                    });
                }
            } else {
                segments.push(ProjectionSegment {
                    source_range: src_start..src_end,
                    display_range: disp_start..disp_end,
                    hidden: false,
                });
            }
        } else if let Some(last_seg) = segments.last_mut() {
            if last_seg.hidden && last_seg.source_range.end == src_start {
                last_seg.source_range.end = src_end;
            } else {
                segments.push(ProjectionSegment {
                    source_range: src_start..src_end,
                    display_range: disp_start..disp_start,
                    hidden: true,
                });
            }
        } else {
            segments.push(ProjectionSegment {
                source_range: src_start..src_end,
                display_range: disp_start..disp_start,
                hidden: true,
            });
        }
    }

    ProjectedLine {
        line_index: info.line_index,
        source_range,
        block: info.block.clone(),
        is_active,
        display_text,
        spans,
        segments,
    }
}
