use std::ops::Range;

use crate::buffer::{Selection, TextBuffer};
use crate::parser::{BlockKind, ParsedDocument};
use crate::projection::{ProjectedLine, RevealContext, project_line};

/// Platform-independent state machine for the Live Preview Markdown editor.
#[derive(Debug, Clone)]
pub struct EditorState {
    buffer: TextBuffer,
    selection: Selection,
    marked_range: Option<Range<usize>>,
    document: ParsedDocument,
    sticky_line: Option<usize>,
    sticky_revealed: Vec<Range<usize>>,
    last_single_line_edit: Option<(u64, usize, isize)>,
}

impl Default for EditorState {
    fn default() -> Self {
        Self::new("")
    }
}

impl EditorState {
    pub fn new(text: &str) -> Self {
        let buffer = TextBuffer::new(text);
        let document = ParsedDocument::parse(&buffer);
        let mut state = Self {
            buffer,
            selection: Selection::caret(0),
            marked_range: None,
            document,
            sticky_line: None,
            sticky_revealed: Vec::new(),
            last_single_line_edit: None,
        };
        state.sync_sticky_revealed();
        state
    }

    pub fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    pub fn text(&self) -> String {
        self.buffer.as_string()
    }

    pub fn set_text(&mut self, text: &str) {
        let next_version = self.buffer.version().wrapping_add(1);
        self.buffer = TextBuffer::new_with_version(text, next_version);
        self.selection = Selection::caret(0);
        self.marked_range = None;
        self.sticky_revealed.clear();
        self.sticky_line = None;
        self.reparse();
        self.sync_sticky_revealed();
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    pub fn cursor(&self) -> usize {
        self.selection.head
    }

    pub fn marked_range(&self) -> Option<Range<usize>> {
        self.marked_range.clone()
    }

    pub fn document(&self) -> &ParsedDocument {
        &self.document
    }

    /// If the latest buffer mutation was a single-line incremental edit that preserved line count
    /// and multi-line block boundaries, returns `(buffer_version, line_index, byte_delta)`.
    pub fn last_single_line_edit(&self) -> Option<(u64, usize, isize)> {
        self.last_single_line_edit
    }

    pub fn reveal_context(&self) -> RevealContext {
        RevealContext {
            cursor: self.selection.head,
            selection: self.selection.range(),
            marked_range: self.marked_range.clone(),
            sticky_ranges: self.sticky_revealed.clone(),
        }
    }

    pub fn project_all_lines(&self) -> Vec<ProjectedLine> {
        let reveal = self.reveal_context();
        self.document
            .lines
            .iter()
            .map(|info| project_line(&self.buffer, info, &reveal))
            .collect()
    }

    pub fn project_line(&self, line_idx: usize) -> Option<ProjectedLine> {
        let info = self.document.lines.get(line_idx)?;
        Some(project_line(&self.buffer, info, &self.reveal_context()))
    }

    pub fn selected_text(&self) -> String {
        self.buffer.slice_bytes(self.selection.range())
    }

    pub fn set_cursor(&mut self, byte_offset: usize) {
        let clamped = self.buffer.clamp_to_char_boundary(byte_offset);
        self.selection = Selection::caret(clamped);
        self.sync_sticky_revealed();
    }

    pub fn set_selection(&mut self, anchor: usize, head: usize) {
        let anchor = self.buffer.clamp_to_char_boundary(anchor);
        let head = self.buffer.clamp_to_char_boundary(head);
        self.selection = Selection::new(anchor, head);
        self.sync_sticky_revealed();
    }

    pub fn select_to(&mut self, head: usize) {
        let head = self.buffer.clamp_to_char_boundary(head);
        self.selection.head = head;
        self.sync_sticky_revealed();
    }

    pub fn select_all(&mut self) {
        self.selection = Selection::new(0, self.buffer.len_bytes());
        self.sync_sticky_revealed();
    }

    pub fn move_left(&mut self, extend: bool) {
        if !extend && !self.selection.is_empty() {
            self.set_cursor(self.selection.start());
            return;
        }
        let target = self.buffer.prev_grapheme_boundary(self.selection.head);
        if extend {
            self.select_to(target);
        } else {
            self.set_cursor(target);
        }
    }

    pub fn move_right(&mut self, extend: bool) {
        if !extend && !self.selection.is_empty() {
            self.set_cursor(self.selection.end());
            return;
        }
        let target = self.buffer.next_grapheme_boundary(self.selection.head);
        if extend {
            self.select_to(target);
        } else {
            self.set_cursor(target);
        }
    }

    pub fn move_word_left(&mut self, extend: bool) {
        let target = self.buffer.prev_word_boundary(self.selection.head);
        if extend {
            self.select_to(target);
        } else {
            self.set_cursor(target);
        }
    }

    pub fn move_word_right(&mut self, extend: bool) {
        let target = self.buffer.next_word_boundary(self.selection.head);
        if extend {
            self.select_to(target);
        } else {
            self.set_cursor(target);
        }
    }

    pub fn move_line_start(&mut self, extend: bool) {
        let line_idx = self.buffer.byte_to_line(self.selection.head);
        let target = self.buffer.line_byte_range(line_idx).start;
        if extend {
            self.select_to(target);
        } else {
            self.set_cursor(target);
        }
    }

    pub fn move_line_end(&mut self, extend: bool) {
        let line_idx = self.buffer.byte_to_line(self.selection.head);
        let target = self.buffer.line_byte_range(line_idx).end;
        if extend {
            self.select_to(target);
        } else {
            self.set_cursor(target);
        }
    }

    pub fn move_doc_start(&mut self, extend: bool) {
        if extend {
            self.select_to(0);
        } else {
            self.set_cursor(0);
        }
    }

    pub fn move_doc_end(&mut self, extend: bool) {
        let end = self.buffer.len_bytes();
        if extend {
            self.select_to(end);
        } else {
            self.set_cursor(end);
        }
    }

    pub fn move_up(&mut self, extend: bool) {
        let cur_line = self.buffer.byte_to_line(self.selection.head);
        if cur_line == 0 {
            self.move_line_start(extend);
            return;
        }
        let cur_start = self.buffer.line_byte_range(cur_line).start;
        let col_chars = self
            .buffer
            .slice_bytes(cur_start..self.selection.head)
            .chars()
            .count();
        let target_range = self.buffer.line_byte_range(cur_line - 1);
        let target_text = self.buffer.slice_bytes(target_range.clone());
        let rel_byte = target_text
            .char_indices()
            .nth(col_chars)
            .map(|(i, _)| i)
            .unwrap_or(target_text.len());
        let target = target_range.start + rel_byte;
        if extend {
            self.select_to(target);
        } else {
            self.set_cursor(target);
        }
    }

    pub fn move_down(&mut self, extend: bool) {
        let cur_line = self.buffer.byte_to_line(self.selection.head);
        if cur_line + 1 >= self.buffer.line_count() {
            self.move_line_end(extend);
            return;
        }
        let cur_start = self.buffer.line_byte_range(cur_line).start;
        let col_chars = self
            .buffer
            .slice_bytes(cur_start..self.selection.head)
            .chars()
            .count();
        let target_range = self.buffer.line_byte_range(cur_line + 1);
        let target_text = self.buffer.slice_bytes(target_range.clone());
        let rel_byte = target_text
            .char_indices()
            .nth(col_chars)
            .map(|(i, _)| i)
            .unwrap_or(target_text.len());
        let target = target_range.start + rel_byte;
        if extend {
            self.select_to(target);
        } else {
            self.set_cursor(target);
        }
    }

    /// Replace an explicit UTF-8 byte range (or the current marked/selected range when `None`)
    /// and commit to undo history.
    pub fn replace_text_in_range(&mut self, range: Option<Range<usize>>, new_text: &str) {
        let target = range
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selection.range());
        let start = self.buffer.clamp_to_char_boundary(target.start);
        let end = self.buffer.clamp_to_char_boundary(target.end).max(start);
        let start_line = self.buffer.byte_to_line(start);
        let end_line = self.buffer.byte_to_line(end);
        let single_line =
            start_line == end_line && !new_text.contains('\n') && !new_text.contains('\r');
        let byte_delta = new_text.len() as isize - (end - start) as isize;

        let before = self.selection;
        let after = Selection::caret(start + new_text.len());
        self.buffer
            .apply_edit(start..end, new_text, before, after, true);
        self.selection = after;
        self.marked_range = None;
        self.sticky_revealed.retain(|r| r.end <= start);
        if single_line
            && self
                .document
                .apply_single_line_edit(&self.buffer, start_line, byte_delta)
        {
            self.last_single_line_edit = Some((self.buffer.version(), start_line, byte_delta));
        } else {
            self.reparse();
        }
        self.sync_sticky_revealed();
    }

    /// IME preedit update: replaces `range` (or current marked/selected range) with `new_text`,
    /// sets `marked_range` when `new_text` is non-empty, and positions the caret using
    /// `new_selected_range_utf16` (relative to `new_text`).
    pub fn replace_and_mark_text_in_range(
        &mut self,
        range_utf8: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
    ) {
        let target = range_utf8
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selection.range());
        let start = self.buffer.clamp_to_char_boundary(target.start);
        let end = self.buffer.clamp_to_char_boundary(target.end).max(start);
        let start_line = self.buffer.byte_to_line(start);
        let end_line = self.buffer.byte_to_line(end);
        let single_line =
            start_line == end_line && !new_text.contains('\n') && !new_text.contains('\r');
        let byte_delta = new_text.len() as isize - (end - start) as isize;

        let before = self.selection;
        let after_sel = if let Some(rel_u16) = new_selected_range_utf16 {
            let rel_start = utf16_offset_to_utf8(new_text, rel_u16.start);
            let rel_end = utf16_offset_to_utf8(new_text, rel_u16.end);
            Selection::new(start + rel_start, start + rel_end)
        } else {
            Selection::caret(start + new_text.len())
        };

        // Do not flood the undo stack with intermediate IME preedit states.
        self.buffer
            .apply_edit(start..end, new_text, before, after_sel, false);
        self.selection = after_sel;
        if new_text.is_empty() {
            self.marked_range = None;
        } else {
            self.marked_range = Some(start..(start + new_text.len()));
        }
        self.sticky_revealed.retain(|r| r.end <= start);
        if single_line
            && self
                .document
                .apply_single_line_edit(&self.buffer, start_line, byte_delta)
        {
            self.last_single_line_edit = Some((self.buffer.version(), start_line, byte_delta));
        } else {
            self.reparse();
        }
        self.sync_sticky_revealed();
    }

    pub fn unmark_text(&mut self) {
        self.marked_range = None;
        self.sync_sticky_revealed();
    }

    pub fn backspace(&mut self) -> bool {
        if !self.selection.is_empty() {
            self.replace_text_in_range(None, "");
            return true;
        }
        let cursor = self.selection.head;
        let prev = self.buffer.prev_grapheme_boundary(cursor);
        if prev == cursor {
            return false;
        }
        self.replace_text_in_range(Some(prev..cursor), "");
        true
    }

    pub fn delete(&mut self) -> bool {
        if !self.selection.is_empty() {
            self.replace_text_in_range(None, "");
            return true;
        }
        let cursor = self.selection.head;
        let next = self.buffer.next_grapheme_boundary(cursor);
        if next == cursor {
            return false;
        }
        self.replace_text_in_range(Some(cursor..next), "");
        true
    }

    /// Smart Enter: continues list/task-list/blockquote items, or clears an empty prefix.
    pub fn insert_newline_smart(&mut self) {
        if !self.selection.is_empty() {
            self.replace_text_in_range(None, "\n");
            return;
        }
        let cursor = self.selection.head;
        let line_idx = self.buffer.byte_to_line(cursor);
        let Some(info) = self.document.lines.get(line_idx).cloned() else {
            self.replace_text_in_range(None, "\n");
            return;
        };

        // Only auto-continue when caret is at or after the block marker.
        let continuation = match &info.block {
            BlockKind::UnorderedListItem { marker_range, .. } if cursor >= marker_range.end => {
                if info.range.end == marker_range.end {
                    // Empty list item: exit list by removing the prefix.
                    self.replace_text_in_range(Some(info.range.start..info.range.end), "");
                    return;
                }
                let prefix = self.buffer.slice_bytes(info.range.start..marker_range.end);
                Some(prefix)
            }
            BlockKind::OrderedListItem {
                number,
                marker_range,
                ..
            } if cursor >= marker_range.end => {
                if info.range.end == marker_range.end {
                    self.replace_text_in_range(Some(info.range.start..info.range.end), "");
                    return;
                }
                let indent = self
                    .buffer
                    .slice_bytes(info.range.start..marker_range.start);
                Some(format!("{}{}. ", indent, number + 1))
            }
            BlockKind::TaskListItem { marker_range, .. } if cursor >= marker_range.end => {
                if info.range.end == marker_range.end {
                    self.replace_text_in_range(Some(info.range.start..info.range.end), "");
                    return;
                }
                let indent = self
                    .buffer
                    .slice_bytes(info.range.start..marker_range.start);
                Some(format!("{indent}- [ ] "))
            }
            BlockKind::BlockQuote { marker_range, .. } if cursor >= marker_range.end => {
                if info.range.end == marker_range.end {
                    self.replace_text_in_range(Some(info.range.start..info.range.end), "");
                    return;
                }
                let prefix = self.buffer.slice_bytes(info.range.start..marker_range.end);
                Some(prefix)
            }
            _ => None,
        };

        if let Some(prefix) = continuation {
            self.replace_text_in_range(None, &format!("\n{prefix}"));
        } else {
            self.replace_text_in_range(None, "\n");
        }
    }

    /// Wrap the current selection with `left` and `right` Markdown markers (e.g. `**` / `**`).
    pub fn wrap_selection(&mut self, left: &str, right: &str) {
        let range = self.selection.range();
        let inner = self.buffer.slice_bytes(range.clone());
        let wrapped = format!("{left}{inner}{right}");
        let before = self.selection;
        let new_anchor = range.start + left.len();
        let new_head = new_anchor + inner.len();
        let after = Selection::new(new_anchor, new_head);
        let start = range.start;
        self.buffer.apply_edit(range, &wrapped, before, after, true);
        self.selection = after;
        self.marked_range = None;
        self.sticky_revealed.retain(|r| r.end <= start);
        self.reparse();
        self.sync_sticky_revealed();
    }

    /// Indent every line touched by the caret/selection by two spaces as a single undo step.
    pub fn indent_lines(&mut self) -> bool {
        self.transform_selected_lines(true)
    }

    /// Remove up to two leading spaces or one leading tab from every line touched by the
    /// caret/selection as a single undo step.
    pub fn outdent_lines(&mut self) -> bool {
        self.transform_selected_lines(false)
    }

    fn selected_line_bounds(&self) -> (usize, usize) {
        let last_line = self.buffer.line_count().saturating_sub(1);
        let range = self.selection.range();
        let start_line = self.buffer.byte_to_line(range.start).min(last_line);
        let mut end_line = self.buffer.byte_to_line(range.end).min(last_line);
        if end_line > start_line && range.end == self.buffer.line_byte_range(end_line).start {
            end_line -= 1;
        }
        (start_line, end_line)
    }

    fn transform_selected_lines(&mut self, indent: bool) -> bool {
        let (start_line, end_line) = self.selected_line_bounds();
        let block_start = self.buffer.line_byte_range(start_line).start;
        let block_end = self.buffer.line_byte_range(end_line).end;
        let old_text = self.buffer.slice_bytes(block_start..block_end);

        let mut old_starts = Vec::new();
        let mut new_starts = Vec::new();
        let mut removed = Vec::new();
        let mut line_lens = Vec::new();
        let mut new_text = String::with_capacity(old_text.len() + 2);
        let mut old_pos = block_start;
        for (idx, line) in old_text.split('\n').enumerate() {
            if idx > 0 {
                new_text.push('\n');
                old_pos += 1;
            }
            old_starts.push(old_pos);
            let remove_len = if indent {
                0
            } else if line.starts_with('\t') {
                1
            } else {
                line.bytes().take_while(|&b| b == b' ').count().min(2)
            };
            removed.push(remove_len);
            line_lens.push(line.len());
            if indent {
                new_text.push_str("  ");
            }
            new_starts.push(block_start + new_text.len());
            if indent {
                new_text.push_str(line);
            } else {
                new_text.push_str(&line[remove_len..]);
            }
            old_pos += line.len();
        }

        if new_text == old_text {
            return false;
        }

        let map = |offset: usize| -> usize {
            for k in (0..old_starts.len()).rev() {
                if offset >= old_starts[k] {
                    let delta = (offset - old_starts[k])
                        .saturating_sub(removed[k])
                        .min(line_lens[k] + 1);
                    return new_starts[k] + delta;
                }
            }
            offset
        };
        let before = self.selection;
        let after = Selection::new(map(before.anchor), map(before.head));
        self.buffer
            .apply_edit(block_start..block_end, &new_text, before, after, true);
        self.selection = after;
        self.marked_range = None;
        self.sticky_revealed.clear();
        self.reparse();
        self.sync_sticky_revealed();
        true
    }

    /// Toggle a GFM task list checkbox (`[ ]` <-> `[x]`) on `line_idx`.
    pub fn toggle_task_at_line(&mut self, line_idx: usize) -> bool {
        let Some(info) = self.document.lines.get(line_idx) else {
            return false;
        };
        let BlockKind::TaskListItem {
            checked,
            checkbox_char_offset,
            ..
        } = info.block
        else {
            return false;
        };
        let replacement = if checked { " " } else { "x" };
        let before = self.selection;
        self.buffer.apply_edit(
            checkbox_char_offset..(checkbox_char_offset + 1),
            replacement,
            before,
            before,
            true,
        );
        self.reparse();
        self.sync_sticky_revealed();
        true
    }

    /// Return all non-overlapping UTF-8 byte ranges matching `query` in the document.
    pub fn find_matches(&self, query: &str, case_sensitive: bool) -> Vec<Range<usize>> {
        if query.is_empty() {
            return Vec::new();
        }
        let text = self.buffer.as_string();
        if case_sensitive {
            text.match_indices(query)
                .map(|(start, matched)| start..(start + matched.len()))
                .collect()
        } else {
            find_matches_case_insensitive(&text, query)
        }
    }

    pub fn undo(&mut self) -> bool {
        if let Some(sel) = self.buffer.undo() {
            self.selection = sel;
            self.marked_range = None;
            self.sticky_revealed.clear();
            self.reparse();
            self.sync_sticky_revealed();
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(sel) = self.buffer.redo() {
            self.selection = sel;
            self.marked_range = None;
            self.sticky_revealed.clear();
            self.reparse();
            self.sync_sticky_revealed();
            true
        } else {
            false
        }
    }

    fn reparse(&mut self) {
        self.last_single_line_edit = None;
        self.document = ParsedDocument::parse(&self.buffer);
    }

    fn sync_sticky_revealed(&mut self) {
        let cur_line = self.buffer.byte_to_line(self.selection.head);
        if self.sticky_line != Some(cur_line) {
            self.sticky_revealed.clear();
            self.sticky_line = Some(cur_line);
        }

        let sel_start = self.selection.start();
        let reveal = RevealContext {
            cursor: self.selection.head,
            selection: self.selection.range(),
            marked_range: self.marked_range.clone(),
            sticky_ranges: Vec::new(),
        };

        let Some(info) = self.document.lines.get(cur_line) else {
            self.sticky_revealed.clear();
            return;
        };

        self.sticky_revealed.retain(|r| {
            (r.end <= sel_start || reveal.intersects(r))
                && info.inlines.iter().any(|n| n.full_range == *r)
        });

        for node in &info.inlines {
            if reveal.intersects(&node.full_range)
                && !self.sticky_revealed.contains(&node.full_range)
            {
                self.sticky_revealed.push(node.full_range.clone());
            }
        }
    }
}

fn utf16_offset_to_utf8(s: &str, utf16_offset: usize) -> usize {
    let mut u16_count = 0;
    for (byte_idx, ch) in s.char_indices() {
        if u16_count >= utf16_offset {
            return byte_idx;
        }
        u16_count += ch.len_utf16();
    }
    s.len()
}

fn find_matches_case_insensitive(text: &str, query: &str) -> Vec<Range<usize>> {
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut lowered = String::with_capacity(text.len());
    // Map each lowered byte index to the original UTF-8 byte range `(orig_start, orig_end)`.
    let mut byte_map: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    for (orig_start, ch) in text.char_indices() {
        let orig_end = orig_start + ch.len_utf8();
        for low_ch in ch.to_lowercase() {
            let start_len = lowered.len();
            lowered.push(low_ch);
            for _ in start_len..lowered.len() {
                byte_map.push((orig_start, orig_end));
            }
        }
    }
    lowered
        .match_indices(&needle)
        .filter_map(|(start, matched)| {
            let end = start + matched.len();
            let orig_start = byte_map.get(start)?.0;
            let orig_end = byte_map.get(end.checked_sub(1)?)?.1;
            Some(orig_start..orig_end)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_preview_hides_and_reveals_heading_and_inline_delimiters() {
        let mut state = EditorState::new("# Hello **world**\nSecond line");
        // Cursor at line 1 -> line 0 is inactive: `# ` and `**` are folded.
        let line1_start = state.buffer().line_byte_range(1).start;
        state.set_cursor(line1_start);
        let p0 = state.project_line(0).unwrap();
        assert!(!p0.is_active);
        assert_eq!(p0.display_text, "Hello world");

        // Move cursor onto "Hello" on line 0 -> `# ` reveals, `**` stays folded.
        state.set_cursor(4);
        let p0 = state.project_line(0).unwrap();
        assert!(p0.is_active);
        assert_eq!(p0.display_text, "# Hello world");

        // Move cursor inside "**world**" -> both `# ` and `**` reveal.
        state.set_cursor(12);
        let p0 = state.project_line(0).unwrap();
        assert_eq!(p0.display_text, "# Hello **world**");
    }

    #[test]
    fn bidirectional_coordinate_mapping_with_cjk_and_folded_markers() {
        let mut state = EditorState::new("## 你好 **世界**\n第二行");
        let line1_start = state.buffer().line_byte_range(1).start;
        state.set_cursor(line1_start);

        let p0 = state.project_line(0).unwrap();
        assert_eq!(p0.display_text, "你好 世界");

        // Display offset 0 ('你') maps back to source byte 3 (after "## ").
        assert_eq!(p0.display_to_source(0), 3);
        // Source byte 3 maps to display offset 0.
        assert_eq!(p0.source_to_display(3), 0);

        // '世' starts at display offset "你好 ".len() = 7, source offset "## 你好 **".len() = 12.
        let disp_shi = "你好 ".len();
        let src_shi = "## 你好 **".len();
        assert_eq!(p0.display_to_source(disp_shi), src_shi);
        assert_eq!(p0.source_to_display(src_shi), disp_shi);
    }

    #[test]
    fn utf16_conversion_handles_cjk_and_emoji() {
        let buf = TextBuffer::new("A中🚀B");
        // 'A' = 1 UTF-8, 1 UTF-16
        // '中' = 3 UTF-8, 1 UTF-16
        // '🚀' = 4 UTF-8, 2 UTF-16
        // 'B' = 1 UTF-8, 1 UTF-16
        assert_eq!(buf.byte_to_utf16(0), 0);
        assert_eq!(buf.byte_to_utf16(1), 1);
        assert_eq!(buf.byte_to_utf16(4), 2);
        assert_eq!(buf.byte_to_utf16(8), 4);
        assert_eq!(buf.byte_to_utf16(9), 5);

        assert_eq!(buf.utf16_to_byte(0), 0);
        assert_eq!(buf.utf16_to_byte(1), 1);
        assert_eq!(buf.utf16_to_byte(2), 4);
        assert_eq!(buf.utf16_to_byte(4), 8);
        assert_eq!(buf.utf16_to_byte(5), 9);
    }

    #[test]
    fn ime_preedit_and_commit_flow() {
        let mut state = EditorState::new("Hello ");
        state.set_cursor(6);

        // User types pinyin "ni" -> marked range 6..8
        state.replace_and_mark_text_in_range(None, "ni", None);
        assert_eq!(state.text(), "Hello ni");
        assert_eq!(state.marked_range(), Some(6..8));

        // User updates pinyin "nihao" -> marked range 6..11
        state.replace_and_mark_text_in_range(None, "nihao", None);
        assert_eq!(state.text(), "Hello nihao");
        assert_eq!(state.marked_range(), Some(6..11));

        // User commits "你好"
        state.replace_text_in_range(None, "你好");
        assert_eq!(state.text(), "Hello 你好");
        assert_eq!(state.marked_range(), None);
        assert_eq!(state.cursor(), "Hello 你好".len());
    }

    #[test]
    fn task_list_toggle_and_undo_redo() {
        let mut state = EditorState::new("- [ ] Write tests\n- [x] Done");
        assert!(state.toggle_task_at_line(0));
        assert_eq!(state.text(), "- [x] Write tests\n- [x] Done");

        assert!(state.undo());
        assert_eq!(state.text(), "- [ ] Write tests\n- [x] Done");

        assert!(state.redo());
        assert_eq!(state.text(), "- [x] Write tests\n- [x] Done");
    }

    #[test]
    fn smart_enter_continues_and_exits_lists() {
        let mut state = EditorState::new("1. First item");
        state.move_doc_end(false);
        state.insert_newline_smart();
        assert_eq!(state.text(), "1. First item\n2. ");

        // Pressing Enter on an empty list item exits the list.
        state.insert_newline_smart();
        assert_eq!(state.text(), "1. First item\n");
    }

    #[test]
    fn link_and_inline_code_folding() {
        let mut state = EditorState::new("Use `cargo test` or [GPUI](https://gpui.rs)\n");
        state.move_doc_end(false);
        let p0 = state.project_line(0).unwrap();
        assert_eq!(p0.display_text, "Use cargo test or GPUI");
        let link_offset = "Use `cargo test` or [GP".len();
        assert_eq!(
            p0.link_url_at(&state.document().lines[0], link_offset),
            Some("https://gpui.rs")
        );
    }

    #[test]
    fn fenced_code_block_classification() {
        let state = EditorState::new("```rust\nfn main() {}\n```\nDone");
        assert!(matches!(
            state.document().lines[0].block,
            BlockKind::CodeFenceStart { ref language } if language == "rust"
        ));
        assert!(matches!(
            state.document().lines[1].block,
            BlockKind::CodeFenceBody { ref language } if language == "rust"
        ));
        assert_eq!(state.document().lines[2].block, BlockKind::CodeFenceEnd);
        assert_eq!(state.document().lines[3].block, BlockKind::Paragraph);
    }

    #[test]
    fn find_matches_case_sensitive_and_insensitive_with_cjk() {
        let state = EditorState::new("医院 A: Pangolin\npangolin 备注 PANGOLIN");
        assert_eq!(state.find_matches("", false), Vec::<Range<usize>>::new());

        let ci = state.find_matches("pangolin", false);
        assert_eq!(ci.len(), 3);
        assert_eq!(state.buffer().slice_bytes(ci[0].clone()), "Pangolin");
        assert_eq!(state.buffer().slice_bytes(ci[1].clone()), "pangolin");
        assert_eq!(state.buffer().slice_bytes(ci[2].clone()), "PANGOLIN");

        let cs = state.find_matches("pangolin", true);
        assert_eq!(cs.len(), 1);
        assert_eq!(state.buffer().slice_bytes(cs[0].clone()), "pangolin");

        let cjk = state.find_matches("备注", false);
        assert_eq!(cjk.len(), 1);
        assert_eq!(state.buffer().slice_bytes(cjk[0].clone()), "备注");
    }
}
