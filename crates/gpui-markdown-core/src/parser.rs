use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use crate::buffer::TextBuffer;

/// Block-level classification of a single logical Markdown line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Heading {
        level: u8,
        /// Byte range (document-absolute) of `# `..`###### `.
        marker_range: Range<usize>,
    },
    BlockQuote {
        depth: u8,
        /// Byte range (document-absolute) of the leading `> ` prefix.
        marker_range: Range<usize>,
    },
    UnorderedListItem {
        indent: usize,
        /// Byte range (document-absolute) of the leading `- ` / `* ` / `+ ` prefix.
        marker_range: Range<usize>,
    },
    OrderedListItem {
        indent: usize,
        number: u64,
        /// Byte range (document-absolute) of the leading `1. ` prefix.
        marker_range: Range<usize>,
    },
    TaskListItem {
        indent: usize,
        checked: bool,
        /// Byte range (document-absolute) of `- [ ] ` / `- [x] `.
        marker_range: Range<usize>,
        /// Byte range (document-absolute) of the character inside `[ ]` / `[x]` (1 byte).
        checkbox_char_offset: usize,
    },
    ThematicBreak,
    CodeFenceStart {
        language: String,
    },
    CodeFenceBody {
        language: String,
    },
    CodeFenceEnd,
    TableRow {
        is_header: bool,
        is_delimiter: bool,
        /// Document-absolute byte ranges of each cell's trimmed content (excluding `|`).
        cells: Vec<Range<usize>>,
        /// Column alignments derived from the delimiter row.
        alignments: Vec<TableAlignment>,
    },
}

/// Column alignment of a GFM table cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableAlignment {
    None,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineKind {
    Strong,
    Emphasis,
    Strikethrough,
    Code,
    Link { url: String },
}

/// An inline Markdown syntax node within a line, with document-absolute byte ranges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineNode {
    pub kind: InlineKind,
    /// Full span including delimiters (e.g. `**bold**` or `[text](url)`).
    pub full_range: Range<usize>,
    /// Opening syntax delimiter (e.g. `**`, `` ` ``, `[`).
    pub open_delim: Range<usize>,
    /// Closing syntax delimiter (e.g. `**`, `` ` ``, `](url)`).
    pub close_delim: Range<usize>,
}

/// Parsed metadata for a single logical line in the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineInfo {
    pub line_index: usize,
    /// Document-absolute byte range excluding trailing newline.
    pub range: Range<usize>,
    pub block: BlockKind,
    pub inlines: Vec<InlineNode>,
}

/// Cached structural parse of the entire document.
#[derive(Debug, Clone, Default)]
pub struct ParsedDocument {
    pub version: u64,
    pub lines: Vec<LineInfo>,
}

impl ParsedDocument {
    pub fn parse(buffer: &TextBuffer) -> Self {
        let line_count = buffer.line_count();
        let mut raw: Vec<(Range<usize>, String)> = Vec::with_capacity(line_count);
        for line_idx in 0..line_count {
            let range = buffer.line_byte_range(line_idx);
            let text = buffer.slice_bytes(range.clone());
            raw.push((range, text));
        }

        // Pass 1: classify fenced code regions (they are excluded from table detection).
        let mut blocks: Vec<Option<BlockKind>> = vec![None; line_count];
        let mut active_fence: Option<(char, usize, String)> = None;
        for (line_idx, (_, text)) in raw.iter().enumerate() {
            if let Some((fence_ch, fence_len, ref lang)) = active_fence {
                if is_closing_fence(text, fence_ch, fence_len) {
                    active_fence = None;
                    blocks[line_idx] = Some(BlockKind::CodeFenceEnd);
                } else {
                    blocks[line_idx] = Some(BlockKind::CodeFenceBody {
                        language: lang.clone(),
                    });
                }
            } else if let Some((fence_ch, fence_len, lang)) = parse_opening_fence(text) {
                active_fence = Some((fence_ch, fence_len, lang.clone()));
                blocks[line_idx] = Some(BlockKind::CodeFenceStart { language: lang });
            }
        }

        // Pass 2: GFM table detection over non-code lines.
        let mut idx = 0;
        while idx < line_count {
            if blocks[idx].is_some() {
                idx += 1;
                continue;
            }
            if raw[idx].1.contains('|')
                && idx + 1 < line_count
                && blocks[idx + 1].is_none()
                && let Some(alignments) = parse_table_delimiter(&raw[idx + 1].1)
            {
                let header_cells = parse_table_cells(&raw[idx].1, raw[idx].0.start);
                blocks[idx] = Some(BlockKind::TableRow {
                    is_header: true,
                    is_delimiter: false,
                    cells: header_cells,
                    alignments: alignments.clone(),
                });
                let delim_cells = parse_table_cells(&raw[idx + 1].1, raw[idx + 1].0.start);
                blocks[idx + 1] = Some(BlockKind::TableRow {
                    is_header: false,
                    is_delimiter: true,
                    cells: delim_cells,
                    alignments: alignments.clone(),
                });
                let mut body = idx + 2;
                while body < line_count {
                    if blocks[body].is_some() {
                        break;
                    }
                    let text = &raw[body].1;
                    if text.trim().is_empty() || !text.contains('|') {
                        break;
                    }
                    let cells = parse_table_cells(text, raw[body].0.start);
                    blocks[body] = Some(BlockKind::TableRow {
                        is_header: false,
                        is_delimiter: false,
                        cells,
                        alignments: alignments.clone(),
                    });
                    body += 1;
                }
                idx = body;
                continue;
            }
            idx += 1;
        }

        // Pass 3: classify remaining lines and parse inline spans.
        let mut lines = Vec::with_capacity(line_count);
        for (line_idx, (range, text)) in raw.into_iter().enumerate() {
            let (block, inlines) = if let Some(block) = blocks[line_idx].take() {
                let inlines = match &block {
                    BlockKind::TableRow {
                        is_delimiter: false,
                        cells,
                        ..
                    } => {
                        let mut inlines = Vec::new();
                        for cell in cells {
                            let rel_start = cell.start.saturating_sub(range.start);
                            let rel_end = cell.end.saturating_sub(range.start).min(text.len());
                            if rel_start < rel_end {
                                inlines
                                    .extend(parse_inlines(&text[rel_start..rel_end], cell.start));
                            }
                        }
                        inlines.sort_by_key(|n| {
                            (n.full_range.start, std::cmp::Reverse(n.full_range.end))
                        });
                        inlines
                    }
                    _ => Vec::new(),
                };
                (block, inlines)
            } else {
                let (block, inline_content_start) = classify_line(&text, range.start);
                let inlines = match inline_content_start {
                    Some(content_rel_start) if content_rel_start < text.len() => {
                        parse_inlines(&text[content_rel_start..], range.start + content_rel_start)
                    }
                    _ => Vec::new(),
                };
                (block, inlines)
            };

            lines.push(LineInfo {
                line_index: line_idx,
                range,
                block,
                inlines,
            });
        }

        Self {
            version: buffer.version(),
            lines,
        }
    }

    /// Incrementally update a single edited line when the edit does not add/remove newlines
    /// and cannot alter multi-line fence or table structure. Returns `true` if the incremental
    /// update succeeded, or `false` if the caller should fall back to `ParsedDocument::parse`.
    pub fn apply_single_line_edit(
        &mut self,
        buffer: &TextBuffer,
        line_idx: usize,
        byte_delta: isize,
    ) -> bool {
        if self.lines.len() != buffer.line_count() || line_idx >= self.lines.len() {
            return false;
        }

        let new_range = buffer.line_byte_range(line_idx);
        let new_text = buffer.slice_bytes(new_range.clone());

        let old_block = &self.lines[line_idx].block;
        match old_block {
            BlockKind::CodeFenceBody { language } => {
                // If the edited line could now close the fence, fall back to full reparse.
                let trimmed = new_text.trim_start_matches(' ');
                if trimmed.starts_with('`') || trimmed.starts_with('~') {
                    return false;
                }
                let lang = language.clone();
                self.lines[line_idx] = LineInfo {
                    line_index: line_idx,
                    range: new_range,
                    block: BlockKind::CodeFenceBody { language: lang },
                    inlines: Vec::new(),
                };
            }
            BlockKind::CodeFenceStart { .. }
            | BlockKind::CodeFenceEnd
            | BlockKind::TableRow { .. } => {
                return false;
            }
            _ => {
                // If this edit might start a fence or interact with a table, fall back.
                if new_text.contains('|') || parse_opening_fence(&new_text).is_some() {
                    return false;
                }
                if line_idx > 0
                    && matches!(self.lines[line_idx - 1].block, BlockKind::TableRow { .. })
                {
                    return false;
                }
                if line_idx + 1 < self.lines.len()
                    && matches!(self.lines[line_idx + 1].block, BlockKind::TableRow { .. })
                {
                    return false;
                }
                let (block, inline_content_start) = classify_line(&new_text, new_range.start);
                let inlines = match inline_content_start {
                    Some(content_rel_start) if content_rel_start < new_text.len() => parse_inlines(
                        &new_text[content_rel_start..],
                        new_range.start + content_rel_start,
                    ),
                    _ => Vec::new(),
                };
                self.lines[line_idx] = LineInfo {
                    line_index: line_idx,
                    range: new_range,
                    block,
                    inlines,
                };
            }
        }

        if byte_delta != 0 {
            for info in &mut self.lines[(line_idx + 1)..] {
                shift_line_info(info, byte_delta);
            }
        }
        self.version = buffer.version();
        true
    }
}

#[inline]
fn shift_offset(offset: usize, delta: isize) -> usize {
    offset.saturating_add_signed(delta)
}

#[inline]
fn shift_range(range: &mut Range<usize>, delta: isize) {
    range.start = shift_offset(range.start, delta);
    range.end = shift_offset(range.end, delta);
}

fn shift_line_info(info: &mut LineInfo, delta: isize) {
    shift_range(&mut info.range, delta);
    match &mut info.block {
        BlockKind::Heading { marker_range, .. }
        | BlockKind::BlockQuote { marker_range, .. }
        | BlockKind::UnorderedListItem { marker_range, .. }
        | BlockKind::OrderedListItem { marker_range, .. } => {
            shift_range(marker_range, delta);
        }
        BlockKind::TaskListItem {
            marker_range,
            checkbox_char_offset,
            ..
        } => {
            shift_range(marker_range, delta);
            *checkbox_char_offset = shift_offset(*checkbox_char_offset, delta);
        }
        BlockKind::TableRow { cells, .. } => {
            for cell in cells {
                shift_range(cell, delta);
            }
        }
        BlockKind::Paragraph
        | BlockKind::ThematicBreak
        | BlockKind::CodeFenceStart { .. }
        | BlockKind::CodeFenceBody { .. }
        | BlockKind::CodeFenceEnd => {}
    }
    for node in &mut info.inlines {
        shift_range(&mut node.full_range, delta);
        shift_range(&mut node.open_delim, delta);
        shift_range(&mut node.close_delim, delta);
    }
}

/// Validate a GFM table delimiter row and return its column alignments.
fn parse_table_delimiter(line: &str) -> Option<Vec<TableAlignment>> {
    let trimmed = line.trim();
    if trimmed.is_empty() || !trimmed.contains('|') {
        return None;
    }
    if !trimmed
        .bytes()
        .all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
    {
        return None;
    }
    let cells = parse_table_cells(line, 0);
    if cells.is_empty() {
        return None;
    }
    let mut alignments = Vec::with_capacity(cells.len());
    for cell in cells {
        let content = &line[cell];
        if content.is_empty() {
            return None;
        }
        let starts_colon = content.starts_with(':');
        let ends_colon = content.ends_with(':');
        let inner = content.strip_prefix(':').unwrap_or(content);
        let inner = inner.strip_suffix(':').unwrap_or(inner);
        if inner.is_empty() || !inner.bytes().all(|b| b == b'-') {
            return None;
        }
        alignments.push(match (starts_colon, ends_colon) {
            (true, true) => TableAlignment::Center,
            (true, false) => TableAlignment::Left,
            (false, true) => TableAlignment::Right,
            (false, false) => TableAlignment::None,
        });
    }
    if alignments.is_empty() {
        return None;
    }
    Some(alignments)
}

/// Split a table row into trimmed cell byte ranges (document-absolute, excluding `|`).
fn parse_table_cells(line: &str, line_start: usize) -> Vec<Range<usize>> {
    let bytes = line.as_bytes();
    let mut start = 0usize;
    let mut end = bytes.len();
    while start < end && (bytes[start] == b' ' || bytes[start] == b'\t') {
        start += 1;
    }
    while end > start && (bytes[end - 1] == b' ' || bytes[end - 1] == b'\t') {
        end -= 1;
    }
    if start < end && bytes[start] == b'|' {
        start += 1;
    }
    if end > start && bytes[end - 1] == b'|' {
        end -= 1;
    }
    let mut cells = Vec::new();
    let mut seg_start = start;
    for pos in start..=end {
        if pos == end || bytes[pos] == b'|' {
            let mut cs = seg_start;
            let mut ce = pos;
            while cs < ce && (bytes[cs] == b' ' || bytes[cs] == b'\t') {
                cs += 1;
            }
            while ce > cs && (bytes[ce - 1] == b' ' || bytes[ce - 1] == b'\t') {
                ce -= 1;
            }
            cells.push((line_start + cs)..(line_start + ce));
            seg_start = pos + 1;
        }
    }
    cells
}

fn parse_opening_fence(line: &str) -> Option<(char, usize, String)> {
    let trimmed = line.trim_start_matches(' ');
    let indent = line.len() - trimmed.len();
    if indent > 3 {
        return None;
    }
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count < 3 {
        return None;
    }
    let rest = &trimmed[count..];
    if first == '`' && rest.contains('`') {
        return None;
    }
    let lang = rest.split_whitespace().next().unwrap_or("").to_owned();
    Some((first, count, lang))
}

fn is_closing_fence(line: &str, fence_ch: char, min_len: usize) -> bool {
    let trimmed = line.trim_start_matches(' ');
    let indent = line.len() - trimmed.len();
    if indent > 3 {
        return false;
    }
    let count = trimmed.chars().take_while(|&c| c == fence_ch).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

/// Classify a non-code-fence line and return `(BlockKind, Option<inline_content_relative_start>)`.
fn classify_line(line: &str, line_start: usize) -> (BlockKind, Option<usize>) {
    // 1. ATX Heading: up to 3 leading spaces, 1..=6 `#`, followed by space/tab or end of line.
    let leading_spaces = line.bytes().take_while(|&b| b == b' ').count();
    if leading_spaces <= 3 {
        let rest = &line[leading_spaces..];
        let hashes = rest.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) {
            let after_hashes = &rest[hashes..];
            if after_hashes.is_empty()
                || after_hashes.starts_with(' ')
                || after_hashes.starts_with('\t')
            {
                let marker_len = leading_spaces + hashes + usize::from(!after_hashes.is_empty());
                return (
                    BlockKind::Heading {
                        level: hashes as u8,
                        marker_range: line_start..(line_start + marker_len),
                    },
                    Some(marker_len),
                );
            }
        }
    }

    // 2. Thematic break: `---`, `***`, `___` (with optional spaces).
    if is_thematic_break(line) {
        return (BlockKind::ThematicBreak, None);
    }

    // 3. Blockquote: one or more `>` prefixes.
    if leading_spaces <= 3 && line[leading_spaces..].starts_with('>') {
        let mut idx = leading_spaces;
        let mut depth: u8 = 0;
        let bytes = line.as_bytes();
        while idx < bytes.len() {
            let ws = bytes[idx..].iter().take_while(|&&b| b == b' ').count();
            if idx + ws < bytes.len() && bytes[idx + ws] == b'>' {
                idx += ws + 1;
                depth = depth.saturating_add(1);
                if idx < bytes.len() && (bytes[idx] == b' ' || bytes[idx] == b'\t') {
                    idx += 1;
                }
            } else {
                break;
            }
        }
        return (
            BlockKind::BlockQuote {
                depth,
                marker_range: line_start..(line_start + idx),
            },
            Some(idx),
        );
    }

    // 4. Task list / Unordered list: `- `, `* `, `+ `
    let indent = line
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    let rest = &line[indent..];
    if let Some(after_bullet) = rest
        .strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .or_else(|| rest.strip_prefix("+ "))
    {
        // Check for GFM task list: `[ ] ` or `[x] ` or `[X] `
        if after_bullet.len() >= 4
            && after_bullet.as_bytes()[0] == b'['
            && matches!(after_bullet.as_bytes()[1], b' ' | b'x' | b'X')
            && after_bullet.as_bytes()[2] == b']'
            && (after_bullet.as_bytes()[3] == b' ' || after_bullet.as_bytes()[3] == b'\t')
        {
            let checked = matches!(after_bullet.as_bytes()[1], b'x' | b'X');
            let checkbox_char_offset = line_start + indent + 2 + 1;
            let marker_end = indent + 2 + 4;
            return (
                BlockKind::TaskListItem {
                    indent,
                    checked,
                    marker_range: (line_start + indent)..(line_start + marker_end),
                    checkbox_char_offset,
                },
                Some(marker_end),
            );
        }
        let marker_end = indent + 2;
        return (
            BlockKind::UnorderedListItem {
                indent,
                marker_range: (line_start + indent)..(line_start + marker_end),
            },
            Some(marker_end),
        );
    }

    // 5. Ordered list: `1. ` or `1) `
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && digits <= 9 && rest.len() > digits + 1 {
        let punct = rest.as_bytes()[digits];
        let space = rest.as_bytes()[digits + 1];
        if (punct == b'.' || punct == b')')
            && (space == b' ' || space == b'\t')
            && let Ok(number) = rest[..digits].parse::<u64>()
        {
            let marker_end = indent + digits + 2;
            return (
                BlockKind::OrderedListItem {
                    indent,
                    number,
                    marker_range: (line_start + indent)..(line_start + marker_end),
                },
                Some(marker_end),
            );
        }
    }

    (BlockKind::Paragraph, Some(0))
}

fn is_thematic_break(line: &str) -> bool {
    let leading = line.bytes().take_while(|&b| b == b' ').count();
    if leading > 3 {
        return false;
    }
    let trimmed = line[leading..].trim();
    if trimmed.len() < 3 {
        return false;
    }
    let mut marker: Option<u8> = None;
    let mut count = 0usize;
    for b in trimmed.bytes() {
        if b == b' ' || b == b'\t' {
            continue;
        }
        if !matches!(b, b'-' | b'*' | b'_') {
            return false;
        }
        match marker {
            None => {
                marker = Some(b);
                count = 1;
            }
            Some(m) if m == b => count += 1,
            Some(_) => return false,
        }
    }
    count >= 3
}

/// Parse inline Markdown spans from a single line's content slice using `pulldown-cmark`.
fn parse_inlines(content: &str, base_offset: usize) -> Vec<InlineNode> {
    // Fast path: skip `pulldown-cmark` completely when no inline delimiter trigger byte exists.
    // Valid for `Options::ENABLE_STRIKETHROUGH` (Strong/Emphasis/Code/Strikethrough/Link all
    // require one of `* _ ` ~ [ <`). Update this list if bare-URL autolinks or other GFM inline
    // options are enabled in the future.
    if !content
        .as_bytes()
        .iter()
        .any(|&b| matches!(b, b'*' | b'_' | b'`' | b'~' | b'[' | b'<'))
    {
        return Vec::new();
    }

    let mut options = Options::empty();
    options.insert(Options::ENABLE_STRIKETHROUGH);

    let parser = Parser::new_ext(content, options).into_offset_iter();
    let mut nodes = Vec::new();
    // Stack of (InlineKind, full_range_relative, content_start, content_end)
    struct OpenSpan {
        kind: InlineKind,
        full_range: Range<usize>,
        first_inner: Option<usize>,
        last_inner: Option<usize>,
    }
    let mut stack: Vec<OpenSpan> = Vec::new();

    for (event, rel_range) in parser {
        match event {
            Event::Start(tag) => {
                let kind = match tag {
                    Tag::Strong => Some(InlineKind::Strong),
                    Tag::Emphasis => Some(InlineKind::Emphasis),
                    Tag::Strikethrough => Some(InlineKind::Strikethrough),
                    Tag::Link { dest_url, .. } => Some(InlineKind::Link {
                        url: dest_url.into_string(),
                    }),
                    _ => None,
                };
                if let Some(kind) = kind {
                    if let Some(parent) = stack.last_mut() {
                        parent.first_inner.get_or_insert(rel_range.start);
                        parent.last_inner = Some(rel_range.end);
                    }
                    stack.push(OpenSpan {
                        kind,
                        full_range: rel_range,
                        first_inner: None,
                        last_inner: None,
                    });
                }
            }
            Event::End(tag_end) => {
                let matches_top = matches!(
                    tag_end,
                    TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link
                );
                if matches_top
                    && let Some(span) = stack.pop()
                    && let (Some(inner_start), Some(inner_end)) =
                        (span.first_inner, span.last_inner)
                {
                    let open_delim =
                        (base_offset + span.full_range.start)..(base_offset + inner_start);
                    let close_delim =
                        (base_offset + inner_end)..(base_offset + span.full_range.end);
                    nodes.push(InlineNode {
                        kind: span.kind,
                        full_range: (base_offset + span.full_range.start)
                            ..(base_offset + span.full_range.end),
                        open_delim,
                        close_delim,
                    });
                }
            }
            Event::Code(_) => {
                if let Some(parent) = stack.last_mut() {
                    parent.first_inner.get_or_insert(rel_range.start);
                    parent.last_inner = Some(rel_range.end);
                }
                let raw = &content[rel_range.clone()];
                let ticks = raw.bytes().take_while(|&b| b == b'`').count();
                if ticks > 0 && raw.len() >= ticks * 2 {
                    let open_delim =
                        (base_offset + rel_range.start)..(base_offset + rel_range.start + ticks);
                    let close_delim =
                        (base_offset + rel_range.end - ticks)..(base_offset + rel_range.end);
                    nodes.push(InlineNode {
                        kind: InlineKind::Code,
                        full_range: (base_offset + rel_range.start)..(base_offset + rel_range.end),
                        open_delim,
                        close_delim,
                    });
                }
            }
            Event::Text(_) | Event::SoftBreak | Event::HardBreak => {
                if let Some(parent) = stack.last_mut() {
                    parent.first_inner.get_or_insert(rel_range.start);
                    parent.last_inner = Some(rel_range.end);
                }
            }
            _ => {}
        }
    }

    nodes.sort_by_key(|n| (n.full_range.start, std::cmp::Reverse(n.full_range.end)));
    nodes
}
