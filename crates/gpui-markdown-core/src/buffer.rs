use std::ops::Range;

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

/// An anchor-head byte selection in the source UTF-8 buffer.
///
/// `anchor` is where the selection started; `head` is the active caret position.
/// When `anchor == head`, the selection is a collapsed caret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn caret(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
        }
    }

    pub fn new(anchor: usize, head: usize) -> Self {
        Self { anchor, head }
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    pub fn is_reversed(&self) -> bool {
        self.head < self.anchor
    }

    pub fn range(&self) -> Range<usize> {
        if self.anchor <= self.head {
            self.anchor..self.head
        } else {
            self.head..self.anchor
        }
    }

    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }
}

#[derive(Debug, Clone)]
struct EditTransaction {
    start: usize,
    old_text: String,
    new_text: String,
    before_selection: Selection,
    after_selection: Selection,
}

/// Rope-backed UTF-8 text buffer with UTF-16 offset mapping and undo/redo history.
#[derive(Debug, Clone)]
pub struct TextBuffer {
    rope: Rope,
    undo_stack: Vec<EditTransaction>,
    redo_stack: Vec<EditTransaction>,
    version: u64,
}

impl Default for TextBuffer {
    fn default() -> Self {
        Self::new("")
    }
}

impl TextBuffer {
    pub fn new(text: &str) -> Self {
        Self::new_with_version(text, 0)
    }

    /// Create a new buffer starting at an explicit `version` (used by `EditorState::set_text`
    /// so downstream version-keyed caches never see a reset to `0`).
    pub fn new_with_version(text: &str, version: u64) -> Self {
        Self {
            rope: Rope::from_str(text),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            version,
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn len_bytes(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.rope.len_bytes() == 0
    }

    pub fn as_string(&self) -> String {
        self.rope.to_string()
    }

    pub fn slice_bytes(&self, range: Range<usize>) -> String {
        let start = self.clamp_to_char_boundary(range.start);
        let end = self.clamp_to_char_boundary(range.end).max(start);
        self.rope.byte_slice(start..end).to_string()
    }

    /// Number of logical lines in the document (always >= 1).
    pub fn line_count(&self) -> usize {
        self.rope.len_lines().max(1)
    }

    /// Byte range of `line_idx` **excluding** any trailing `\n` or `\r\n`.
    pub fn line_byte_range(&self, line_idx: usize) -> Range<usize> {
        let line_idx = line_idx.min(self.line_count().saturating_sub(1));
        let start = self.rope.line_to_byte(line_idx);
        let line = self.rope.line(line_idx);
        let mut len = line.len_bytes();
        if len > 0 && line.byte(len - 1) == b'\n' {
            len -= 1;
            if len > 0 && line.byte(len - 1) == b'\r' {
                len -= 1;
            }
        }
        start..(start + len)
    }

    /// Byte range of `line_idx` **including** any trailing newline.
    pub fn line_byte_range_with_newline(&self, line_idx: usize) -> Range<usize> {
        let line_idx = line_idx.min(self.line_count().saturating_sub(1));
        let start = self.rope.line_to_byte(line_idx);
        let len = self.rope.line(line_idx).len_bytes();
        start..(start + len)
    }

    pub fn line_text(&self, line_idx: usize) -> String {
        self.slice_bytes(self.line_byte_range(line_idx))
    }

    pub fn byte_to_line(&self, byte: usize) -> usize {
        let byte = byte.min(self.len_bytes());
        self.rope.byte_to_line(byte)
    }

    /// Clamp a byte offset to a valid UTF-8 character boundary within `0..=len_bytes()`.
    pub fn clamp_to_char_boundary(&self, byte: usize) -> usize {
        let mut b = byte.min(self.len_bytes());
        while b > 0 && !self.is_char_boundary(b) {
            b -= 1;
        }
        b
    }

    pub fn is_char_boundary(&self, byte: usize) -> bool {
        if byte > self.len_bytes() {
            return false;
        }
        if byte == 0 || byte == self.len_bytes() {
            return true;
        }
        let char_idx = self.rope.byte_to_char(byte);
        self.rope.char_to_byte(char_idx) == byte
    }

    pub fn prev_grapheme_boundary(&self, byte: usize) -> usize {
        let byte = self.clamp_to_char_boundary(byte);
        if byte == 0 {
            return 0;
        }
        let line_idx = self.byte_to_line(byte);
        let line_start = self.rope.line_to_byte(line_idx);
        if byte == line_start {
            // Step across the newline at the end of the previous line.
            if line_idx == 0 {
                return 0;
            }
            let prev_end = self.line_byte_range(line_idx - 1).end;
            return prev_end;
        }
        let prefix = self.slice_bytes(line_start..byte);
        let prev_rel = prefix
            .grapheme_indices(true)
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0);
        line_start + prev_rel
    }

    pub fn next_grapheme_boundary(&self, byte: usize) -> usize {
        let byte = self.clamp_to_char_boundary(byte);
        let total = self.len_bytes();
        if byte >= total {
            return total;
        }
        let line_idx = self.byte_to_line(byte);
        let line_range = self.line_byte_range(line_idx);
        if byte >= line_range.end {
            // Step across the newline into the next line.
            return self.line_byte_range_with_newline(line_idx).end.min(total);
        }
        let suffix = self.slice_bytes(byte..line_range.end);
        let step = suffix.graphemes(true).next().map(|g| g.len()).unwrap_or(0);
        (byte + step).min(total)
    }

    pub fn prev_word_boundary(&self, byte: usize) -> usize {
        let byte = self.clamp_to_char_boundary(byte);
        if byte == 0 {
            return 0;
        }
        let line_idx = self.byte_to_line(byte);
        let line_start = self.rope.line_to_byte(line_idx);
        if byte == line_start {
            return self.prev_grapheme_boundary(byte);
        }
        let prefix = self.slice_bytes(line_start..byte);
        let mut last_non_ws = 0;
        for (idx, word) in prefix.split_word_bound_indices() {
            if !word.chars().all(char::is_whitespace) {
                last_non_ws = idx;
            }
        }
        line_start + last_non_ws
    }

    pub fn next_word_boundary(&self, byte: usize) -> usize {
        let byte = self.clamp_to_char_boundary(byte);
        let total = self.len_bytes();
        if byte >= total {
            return total;
        }
        let line_idx = self.byte_to_line(byte);
        let line_range = self.line_byte_range(line_idx);
        if byte >= line_range.end {
            return self.next_grapheme_boundary(byte);
        }
        let suffix = self.slice_bytes(byte..line_range.end);
        let mut seen_word = false;
        for (idx, word) in suffix.split_word_bound_indices() {
            let is_ws = word.chars().all(char::is_whitespace);
            if !is_ws {
                if seen_word {
                    return byte + idx;
                }
                seen_word = true;
                let end = byte + idx + word.len();
                if end == line_range.end {
                    return end;
                }
            } else if seen_word {
                return byte + idx;
            }
        }
        line_range.end
    }

    pub fn byte_to_utf16(&self, byte: usize) -> usize {
        let byte = self.clamp_to_char_boundary(byte);
        let char_idx = self.rope.byte_to_char(byte);
        self.rope.char_to_utf16_cu(char_idx)
    }

    pub fn utf16_to_byte(&self, utf16: usize) -> usize {
        let clamped = utf16.min(self.rope.len_utf16_cu());
        let char_idx = self.rope.utf16_cu_to_char(clamped);
        self.rope.char_to_byte(char_idx)
    }

    pub fn range_byte_to_utf16(&self, range: Range<usize>) -> Range<usize> {
        self.byte_to_utf16(range.start)..self.byte_to_utf16(range.end)
    }

    pub fn range_utf16_to_byte(&self, range: Range<usize>) -> Range<usize> {
        self.utf16_to_byte(range.start)..self.utf16_to_byte(range.end)
    }

    /// Replace `range` with `new_text`. When `record_history` is true, pushes an undo entry
    /// and clears the redo stack.
    pub fn apply_edit(
        &mut self,
        range: Range<usize>,
        new_text: &str,
        before_selection: Selection,
        after_selection: Selection,
        record_history: bool,
    ) {
        let start = self.clamp_to_char_boundary(range.start);
        let end = self.clamp_to_char_boundary(range.end).max(start);
        let old_text = self.slice_bytes(start..end);

        if old_text == new_text {
            return;
        }

        let start_char = self.rope.byte_to_char(start);
        let end_char = self.rope.byte_to_char(end);
        self.rope.remove(start_char..end_char);
        if !new_text.is_empty() {
            self.rope.insert(start_char, new_text);
        }
        self.version = self.version.wrapping_add(1);

        if record_history {
            self.redo_stack.clear();
            self.undo_stack.push(EditTransaction {
                start,
                old_text,
                new_text: new_text.to_owned(),
                before_selection,
                after_selection,
            });
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo(&mut self) -> Option<Selection> {
        let tx = self.undo_stack.pop()?;
        let start_char = self.rope.byte_to_char(tx.start);
        let end_char = self.rope.byte_to_char(tx.start + tx.new_text.len());
        self.rope.remove(start_char..end_char);
        if !tx.old_text.is_empty() {
            self.rope.insert(start_char, &tx.old_text);
        }
        self.version = self.version.wrapping_add(1);
        let sel = tx.before_selection;
        self.redo_stack.push(tx);
        Some(sel)
    }

    pub fn redo(&mut self) -> Option<Selection> {
        let tx = self.redo_stack.pop()?;
        let start_char = self.rope.byte_to_char(tx.start);
        let end_char = self.rope.byte_to_char(tx.start + tx.old_text.len());
        self.rope.remove(start_char..end_char);
        if !tx.new_text.is_empty() {
            self.rope.insert(start_char, &tx.new_text);
        }
        self.version = self.version.wrapping_add(1);
        let sel = tx.after_selection;
        self.undo_stack.push(tx);
        Some(sel)
    }
}
