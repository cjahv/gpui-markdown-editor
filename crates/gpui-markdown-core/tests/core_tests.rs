use gpui_markdown_core::{
    BlockKind, EditorState, InlineKind, InlineStyle, ParsedDocument, ProjectedLine, Selection,
    TableAlignment, TextBuffer,
};

type TableRowParts = (bool, bool, Vec<std::ops::Range<usize>>, Vec<TableAlignment>);

fn table_row(block: &BlockKind) -> Option<TableRowParts> {
    match block {
        BlockKind::TableRow {
            is_header,
            is_delimiter,
            cells,
            alignments,
        } => Some((*is_header, *is_delimiter, cells.clone(), alignments.clone())),
        _ => None,
    }
}

fn style_at(line: &ProjectedLine, display_byte: usize) -> InlineStyle {
    line.spans
        .iter()
        .find(|s| display_byte >= s.range.start && display_byte < s.range.end)
        .map(|s| s.style.clone())
        .expect("display byte covered by a styled span")
}

fn style_for_char(line: &ProjectedLine, needle: &str) -> InlineStyle {
    let disp = line
        .display_text
        .find(needle)
        .expect("needle in display text");
    style_at(line, disp)
}

#[test]
fn gfm_table_parse_header_delimiter_and_body() {
    let text = "| Name | Age | City |\n| :--- | :---: | ---: |\n| Alice | 30 | 北京 |\n| Bob | 25 | 上海 |\n\nAfter";
    let buffer = TextBuffer::new(text);
    let doc = ParsedDocument::parse(&buffer);
    assert_eq!(doc.lines.len(), 6);

    let (is_header, is_delim, cells, alignments) = table_row(&doc.lines[0].block).unwrap();
    assert!(is_header);
    assert!(!is_delim);
    assert_eq!(cells.len(), 3);
    assert_eq!(
        alignments,
        vec![
            TableAlignment::Left,
            TableAlignment::Center,
            TableAlignment::Right
        ]
    );
    let cell_texts: Vec<String> = cells
        .iter()
        .map(|r| buffer.slice_bytes(r.clone()))
        .collect();
    assert_eq!(cell_texts, vec!["Name", "Age", "City"]);

    let (is_header, is_delim, cells, _) = table_row(&doc.lines[1].block).unwrap();
    assert!(!is_header);
    assert!(is_delim);
    assert_eq!(cells.len(), 3);

    let (is_header, is_delim, cells, _) = table_row(&doc.lines[2].block).unwrap();
    assert!(!is_header);
    assert!(!is_delim);
    let cell_texts: Vec<String> = cells
        .iter()
        .map(|r| buffer.slice_bytes(r.clone()))
        .collect();
    assert_eq!(cell_texts, vec!["Alice", "30", "北京"]);

    assert!(matches!(doc.lines[3].block, BlockKind::TableRow { .. }));
    assert_eq!(doc.lines[4].block, BlockKind::Paragraph);
    assert_eq!(doc.lines[5].block, BlockKind::Paragraph);
}

#[test]
fn gfm_table_without_outer_pipes_and_alignment_none() {
    let text = "a | b\n--- | ---\n1 | 2";
    let buffer = TextBuffer::new(text);
    let doc = ParsedDocument::parse(&buffer);
    let (is_header, _, cells, alignments) = table_row(&doc.lines[0].block).unwrap();
    assert!(is_header);
    assert_eq!(cells.len(), 2);
    assert_eq!(alignments, vec![TableAlignment::None, TableAlignment::None]);
    assert!(matches!(
        doc.lines[1].block,
        BlockKind::TableRow {
            is_delimiter: true,
            ..
        }
    ));
    assert!(matches!(
        doc.lines[2].block,
        BlockKind::TableRow {
            is_header: false,
            is_delimiter: false,
            ..
        }
    ));
}

#[test]
fn non_table_pipe_lines_stay_paragraph_and_code_fence_is_excluded() {
    let text = "just a | b line\n\n```\n| h | i |\n| - | - |\n```";
    let buffer = TextBuffer::new(text);
    let doc = ParsedDocument::parse(&buffer);
    assert_eq!(doc.lines[0].block, BlockKind::Paragraph);
    assert!(matches!(
        doc.lines[3].block,
        BlockKind::CodeFenceBody { .. }
    ));
    assert!(matches!(
        doc.lines[4].block,
        BlockKind::CodeFenceBody { .. }
    ));
}

#[test]
fn table_row_inline_markdown_inside_cells_is_parsed() {
    let text = "| Head **bold** | Second |\n| --- | --- |\n| cell *em* | `code` |";
    let buffer = TextBuffer::new(text);
    let doc = ParsedDocument::parse(&buffer);
    let header_inlines = &doc.lines[0].inlines;
    assert!(header_inlines.iter().any(|n| n.kind == InlineKind::Strong));
    let body_inlines = &doc.lines[2].inlines;
    assert!(body_inlines.iter().any(|n| n.kind == InlineKind::Emphasis));
    assert!(body_inlines.iter().any(|n| n.kind == InlineKind::Code));
    // Inline ranges are document-absolute.
    for node in header_inlines.iter().chain(body_inlines.iter()) {
        let slice = buffer.slice_bytes(node.full_range.clone());
        assert!(
            slice.starts_with("**") || slice.starts_with('*') || slice.starts_with('`'),
            "unexpected inline slice: {slice:?}"
        );
    }
}

#[test]
fn table_projection_folds_delimiter_row_and_styles_pipes_and_header() {
    let mut state = EditorState::new("| 名称 | 值 |\n| --- | :---: |\n| 苹果 | 1 |\n\n");
    // Cursor on blank trailing line: entire table inactive.
    let last_line = state.buffer().line_count() - 1;
    let blank_start = state.buffer().line_byte_range(last_line).start;
    state.set_cursor(blank_start);

    // Delimiter row is folded away when inactive.
    let delim = state.project_line(1).unwrap();
    assert!(!delim.is_active);
    assert_eq!(delim.display_text, "");

    // Header row: pipes are syntax markers, cell text is bold, CJK intact.
    let header = state.project_line(0).unwrap();
    assert_eq!(header.display_text, "| 名称 | 值 |");
    let pipe_style = style_for_char(&header, "|");
    assert!(pipe_style.syntax_marker);
    assert!(!pipe_style.bold);
    let name_style = style_for_char(&header, "名");
    assert!(name_style.bold);
    assert!(!name_style.syntax_marker);

    // Body row: pipes are syntax markers, text is not bold.
    let body = state.project_line(2).unwrap();
    assert_eq!(body.display_text, "| 苹果 | 1 |");
    let apple_style = style_for_char(&body, "苹");
    assert!(!apple_style.bold);
    assert!(!apple_style.syntax_marker);

    // Activate the delimiter row: it becomes visible and fully syntax-marked.
    let delim_start = state.buffer().line_byte_range(1).start;
    state.set_cursor(delim_start);
    let delim = state.project_line(1).unwrap();
    assert!(delim.is_active);
    assert_eq!(delim.display_text, "| --- | :---: |");
    let dash_style = style_for_char(&delim, "-");
    assert!(dash_style.syntax_marker);
}

#[test]
fn indent_single_line_and_cursor_tracks_inserted_spaces() {
    let mut state = EditorState::new("hello\nworld");
    state.set_cursor(8); // "wo|rld"
    assert!(state.indent_lines());
    assert_eq!(state.text(), "hello\n  world");
    assert_eq!(state.cursor(), 10);
    // Caret remains on "r" of world (2 spaces shifted it).
    assert_eq!(state.selected_text(), "");
}

#[test]
fn indent_at_line_start_places_cursor_after_indent() {
    let mut state = EditorState::new("hello");
    state.set_cursor(0);
    assert!(state.indent_lines());
    assert_eq!(state.text(), "  hello");
    assert_eq!(state.cursor(), 2);
}

#[test]
fn indent_multi_line_selection_and_excludes_trailing_line_start() {
    let mut state = EditorState::new("a\nb\nc");
    // Select "a\nb\n" (ends at start of line "c").
    state.set_selection(0, 4);
    assert!(state.indent_lines());
    assert_eq!(state.text(), "  a\n  b\nc");
    assert_eq!(state.selection(), Selection::new(2, 8));
    assert_eq!(state.selected_text(), "a\n  b\n");
}

#[test]
fn outdent_single_line_spaces_and_tab() {
    let mut state = EditorState::new("    four");
    state.set_cursor(6);
    assert!(state.outdent_lines());
    assert_eq!(state.text(), "  four");
    assert_eq!(state.cursor(), 4);

    let mut tabbed = EditorState::new("\tindented");
    tabbed.set_cursor(3);
    assert!(tabbed.outdent_lines());
    assert_eq!(tabbed.text(), "indented");
    assert_eq!(tabbed.cursor(), 2);

    // No indent: no-op, no history entry.
    let mut plain = EditorState::new("plain");
    assert!(!plain.outdent_lines());
    assert_eq!(plain.text(), "plain");
    assert!(!plain.undo());
}

#[test]
fn outdent_multi_line_selection_mixed_prefixes() {
    let mut state = EditorState::new("  one\n\t two\nnone");
    state.set_selection(0, state.buffer().len_bytes());
    assert!(state.outdent_lines());
    assert_eq!(state.text(), "one\n two\nnone");
}

#[test]
fn indent_and_outdent_are_single_undo_redo_units() {
    let mut state = EditorState::new("x\ny");
    state.set_selection(0, state.buffer().len_bytes());
    assert!(state.indent_lines());
    assert_eq!(state.text(), "  x\n  y");

    assert!(state.outdent_lines());
    assert_eq!(state.text(), "x\ny");

    assert!(state.undo());
    assert_eq!(state.text(), "  x\n  y");
    assert!(state.undo());
    assert_eq!(state.text(), "x\ny");
    assert!(!state.undo());

    assert!(state.redo());
    assert_eq!(state.text(), "  x\n  y");
    assert!(state.redo());
    assert_eq!(state.text(), "x\ny");
}

#[test]
fn nested_bold_and_italic_inline_styles() {
    let mut state = EditorState::new("**bold *italic***\n");
    state.set_cursor(state.buffer().len_bytes());
    let line = state.project_line(0).unwrap();
    assert_eq!(line.display_text, "bold italic");

    let bold_style = style_for_char(&line, "bold");
    assert!(bold_style.bold);
    assert!(!bold_style.italic);

    let italic_style = style_for_char(&line, "italic");
    assert!(italic_style.bold);
    assert!(italic_style.italic);

    // Both delimiters are folded when the line is inactive.
    let info = &state.document().lines[0];
    assert!(info.inlines.iter().any(|n| n.kind == InlineKind::Strong));
    assert!(info.inlines.iter().any(|n| n.kind == InlineKind::Emphasis));
}

#[test]
fn nested_inline_delimiters_reveal_when_active() {
    let mut state = EditorState::new("**bold *italic***\n");
    state.set_cursor(3);
    let line = state.project_line(0).unwrap();
    // Cursor inside the strong span only: outer `**` reveals, inner `*` stays folded.
    assert_eq!(line.display_text, "**bold italic**");
    let strong = style_for_char(&line, "**");
    assert!(strong.syntax_marker);
    let italic = style_for_char(&line, "italic");
    assert!(italic.bold && italic.italic && !italic.syntax_marker);

    // Cursor inside the italic span: both delimiters reveal.
    state.set_cursor(10);
    let line = state.project_line(0).unwrap();
    assert_eq!(line.display_text, "**bold *italic***");
    let inner_star = style_for_char(&line, "*italic");
    assert!(inner_star.syntax_marker);
}

#[test]
fn cross_line_selection_delete_and_undo() {
    let mut state = EditorState::new("第一行\n第二行\n第三行");
    let start = "第一行\n".len();
    let end = start + "第二".len();
    state.set_selection(start, end);
    assert_eq!(state.selected_text(), "第二");
    assert!(state.backspace());
    assert_eq!(state.text(), "第一行\n行\n第三行");

    assert!(state.undo());
    assert_eq!(state.text(), "第一行\n第二行\n第三行");
}

#[test]
fn cjk_and_emoji_grapheme_navigation() {
    let mut state = EditorState::new("中🚀a");
    assert_eq!(state.cursor(), 0);

    state.move_right(false);
    assert_eq!(state.cursor(), "中".len());
    state.move_right(false);
    assert_eq!(state.cursor(), "中🚀".len());
    state.move_right(false);
    assert_eq!(state.cursor(), "中🚀a".len());

    state.move_left(false);
    assert_eq!(state.cursor(), "中🚀".len());
    state.move_left(false);
    assert_eq!(state.cursor(), "中".len());
    state.move_left(false);
    assert_eq!(state.cursor(), 0);
}

#[test]
fn delete_across_emoji_and_cjk_boundaries() {
    let mut state = EditorState::new("👨‍👩‍👧中🚀");
    // Family emoji is one grapheme cluster; deleting forward removes the whole cluster.
    state.set_cursor(0);
    assert!(state.delete());
    assert_eq!(state.text(), "中🚀");
    // Backspace after "中" removes the 3-byte CJK char, not part of the emoji.
    state.set_cursor("中".len());
    assert!(state.backspace());
    assert_eq!(state.text(), "🚀");
}

#[test]
fn sticky_preceding_inline_stays_expanded_when_clicking_after_it() {
    let mut state = EditorState::new("pre **bold** mid *italic* end\nnext line");
    let next_line = state.buffer().line_byte_range(1).start;

    // Start on line 1 so line 0 is folded.
    state.set_cursor(next_line);
    assert_eq!(
        state.project_line(0).unwrap().display_text,
        "pre bold mid italic end"
    );

    // Click inside **bold** -> expands **bold** only.
    let in_bold = "pre **bo".len();
    state.set_cursor(in_bold);
    assert_eq!(
        state.project_line(0).unwrap().display_text,
        "pre **bold** mid italic end"
    );

    // Click after **bold** inside *italic* -> **bold** stays expanded, *italic* also expands.
    let in_italic = "pre **bold** mid *it".len();
    state.set_cursor(in_italic);
    assert_eq!(
        state.project_line(0).unwrap().display_text,
        "pre **bold** mid *italic* end"
    );

    // Click on trailing plain text -> both preceding expanded elements remain expanded.
    let in_end = "pre **bold** mid *italic* e".len();
    state.set_cursor(in_end);
    assert_eq!(
        state.project_line(0).unwrap().display_text,
        "pre **bold** mid *italic* end"
    );

    // Click between **bold** and *italic* -> **bold** stays expanded, *italic* collapses.
    let in_mid = "pre **bold** m".len();
    state.set_cursor(in_mid);
    assert_eq!(
        state.project_line(0).unwrap().display_text,
        "pre **bold** mid italic end"
    );

    // Click before **bold** -> **bold** collapses too.
    state.set_cursor(1);
    assert_eq!(
        state.project_line(0).unwrap().display_text,
        "pre bold mid italic end"
    );

    // Expand **bold** again, edit after it -> **bold** stays expanded.
    state.set_cursor(in_bold);
    state.set_cursor(in_mid);
    state.replace_text_in_range(None, "X");
    assert_eq!(
        state.project_line(0).unwrap().display_text,
        "pre **bold** mXid italic end"
    );

    // Move to another line -> all sticky spans on line 0 collapse.
    let next_line = state.buffer().line_byte_range(1).start;
    state.set_cursor(next_line);
    assert_eq!(
        state.project_line(0).unwrap().display_text,
        "pre bold mXid italic end"
    );
}
