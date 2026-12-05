//! Nested blockquotes through the whole note view: bars per level, the configurable step, wrapped rows,
//! row heights, callouts mixed with quotes, and click columns.
use super::tests::{draw, GoldenApp};
use ratatui::buffer::Buffer;

fn quote_app(content: &str, indent: u16) -> GoldenApp {
    let mut fixture = GoldenApp::with_content(content);
    fixture.app.state.config.content.blockquote_indent = indent;
    fixture
}

/// The rows of the note pane (inside its border) as text.
fn rows(fixture: &GoldenApp, buffer: &Buffer) -> Vec<String> {
    let area = fixture.app.state.content_area;
    (area.y..area.y + area.height).map(|y| (area.x..area.x + area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect::<String>().trim_end().to_string()).collect()
}

fn screen(fixture: &mut GoldenApp, width: u16, height: u16) -> Vec<String> {
    let buffer = draw(fixture, width, height);
    rows(fixture, &buffer)
}

fn has_row(rows: &[String], expected: &str) -> bool {
    rows.iter().any(|row| row.contains(expected))
}

#[test]
fn every_nesting_level_is_its_own_bar_at_the_default_step() {
    let mut fixture = quote_app("> one\n> > two\n>>> three\n> > > > four\n>>>>>> six\n>text without space\n", 1);
    let rows = screen(&mut fixture, 160, 20);
    assert!(has_row(&rows, "┃ one"), "{rows:#?}");
    assert!(has_row(&rows, "┃ ┃ two"), "{rows:#?}");
    assert!(has_row(&rows, "┃ ┃ ┃ three"), "{rows:#?}");
    assert!(has_row(&rows, "┃ ┃ ┃ ┃ four"), "{rows:#?}");
    assert!(has_row(&rows, "┃ ┃ ┃ ┃ ┃ ┃ six"), "{rows:#?}");
    assert!(has_row(&rows, "┃ text without space"), "{rows:#?}");
    assert!(rows.iter().all(|row| !row.contains(">")), "markers are not shown: {rows:#?}");
}

#[test]
fn a_blank_marker_line_keeps_its_bars() {
    let mut fixture = quote_app("> a\n>\n> > b\n> >\n", 1);
    let rows = screen(&mut fixture, 160, 20);
    let bar_rows: Vec<&str> = rows.iter().map(String::as_str).filter(|row| row.contains('┃')).collect();
    assert_eq!(bar_rows.len(), 4, "{rows:#?}");
    assert!(bar_rows[1].trim() == "┃", "{bar_rows:?}");
    assert!(bar_rows[3].trim() == "┃ ┃", "{bar_rows:?}");
}

#[test]
fn the_step_between_bars_is_configurable_in_whole_spaces() {
    let mut fixture = quote_app("> one\n> > two\n> > > three\n", 3);
    let rows = screen(&mut fixture, 160, 20);
    assert!(has_row(&rows, "┃   one"), "{rows:#?}");
    assert!(has_row(&rows, "┃   ┃   two"), "{rows:#?}");
    assert!(has_row(&rows, "┃   ┃   ┃   three"), "{rows:#?}");
    let mut tight = quote_app("> one\n> > two\n", 0);
    let rows = screen(&mut tight, 160, 20);
    assert!(has_row(&rows, "┃one"), "{rows:#?}");
    assert!(has_row(&rows, "┃┃two"), "{rows:#?}");
    let mut capped = quote_app("> > two\n", 200);
    let rows = screen(&mut capped, 160, 20);
    assert!(has_row(&rows, &format!("┃{}┃{}two", " ".repeat(8), " ".repeat(8))), "{rows:#?}");
}

const LONG: &str = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec romeo sierra tango";

#[test]
fn wrapped_rows_repeat_every_bar_of_their_depth() {
    for indent in [1, 3] {
        let mut fixture = quote_app(&format!("> > > {LONG}\nAfter\n"), indent);
        let rows = screen(&mut fixture, 90, 20);
        let bars = format!("{}{}", "┃", " ".repeat(indent as usize)).repeat(3);
        let first = rows.iter().position(|row| row.contains("alpha")).unwrap();
        let after = rows.iter().position(|row| row.contains("After")).unwrap();
        assert!(after - first >= 3, "the text wraps over several rows: {rows:#?}");
        for row in &rows[first..after] {
            assert!(row.starts_with(&format!("  {bars}")), "every wrapped row keeps the bars (indent {indent}): {row:?}");
        }
        let text: Vec<&str> = rows[first..after].iter().map(|row| row.trim_start_matches(['┃', ' '])).collect();
        assert_eq!(text.join(" "), LONG, "no word is lost or repeated");
    }
}

#[test]
fn row_heights_match_the_rows_drawn_at_any_depth_and_width() {
    for (depth, indent, width) in [(1usize, 1u16, 60u16), (3, 1, 70), (6, 1, 100), (2, 3, 66), (5, 4, 110), (12, 1, 60)] {
        let marker = vec![">"; depth].join(" ");
        let mut fixture = quote_app(&format!("{marker} {LONG}\nAfter\nafter two\n"), indent);
        let rows = screen(&mut fixture, width, 40);
        let first = rows.iter().position(|row| row.contains('┃')).unwrap();
        let after = rows.iter().position(|row| row.contains("After")).unwrap();
        let drawn = rows[first..].iter().take_while(|row| row.contains('┃')).count();
        assert_eq!(after - first, drawn, "depth {depth} indent {indent} width {width}: {rows:#?}");
        assert_eq!(fixture.app.state.content_item_rects[0].1.height as usize, drawn, "depth {depth} indent {indent} width {width}");
        assert!(rows.iter().any(|row| row.contains("after two")), "the lines after the quote stay in place: {rows:#?}");
    }
}

#[test]
fn absurdly_deep_quotes_keep_their_text_on_screen() {
    let mut fixture = quote_app(&format!("{} deep text\nAfter\n", ">".repeat(200)), 1);
    let rows = screen(&mut fixture, 90, 20);
    assert!(has_row(&rows, "deep"), "{rows:#?}");
    assert!(has_row(&rows, "After"), "{rows:#?}");
}

#[test]
fn quotes_and_callouts_nest_inside_each_other() {
    let note = "> outer\n> > [!tip] Inner title\n> > inner body\n\n> [!note] Head\n> body\n> > nested\n> > > deeper\n";
    let mut fixture = quote_app(note, 1);
    let rows = screen(&mut fixture, 160, 20);
    assert!(has_row(&rows, "┃ outer"), "{rows:#?}");
    assert!(has_row(&rows, "┃ ┃ ✦ Inner title"), "a callout inside a quote: {rows:#?}");
    assert!(has_row(&rows, "┃ ┃ inner body"), "{rows:#?}");
    assert!(has_row(&rows, "┃ ✎ Head") || has_row(&rows, "┃ ℹ Head") || rows.iter().any(|row| row.contains("┃ ") && row.contains("Head")), "{rows:#?}");
    assert!(has_row(&rows, "┃ body"), "{rows:#?}");
    assert!(has_row(&rows, "┃ ┃ nested"), "a quote inside a callout: {rows:#?}");
    assert!(has_row(&rows, "┃ ┃ ┃ deeper"), "{rows:#?}");
}

#[test]
fn bars_take_the_callout_colour_first_and_the_quote_colour_after() {
    let mut fixture = quote_app("> [!note] Head\n> > nested\n> > > deeper\n", 1);
    let buffer = draw(&mut fixture, 100, 20);
    let rows = rows(&fixture, &buffer);
    let area = fixture.app.state.content_area;
    let y = area.y + rows.iter().position(|row| row.contains("deeper")).unwrap() as u16;
    let theme = &fixture.app.state.theme;
    let bar_x: Vec<u16> = (area.x..area.x + area.width).filter(|&x| buffer[(x, y)].symbol() == "┃").collect();
    assert_eq!(bar_x.len(), 3, "{rows:#?}");
    assert_eq!(buffer[(bar_x[0], y)].fg, theme.info);
    assert_eq!(buffer[(bar_x[1], y)].fg, theme.content.blockquote);
    assert_eq!(buffer[(bar_x[2], y)].fg, theme.content.blockquote);
}

#[test]
fn wrapped_callout_bodies_and_headers_keep_the_bar_at_a_wide_step() {
    let mut fixture = quote_app(&format!("> [!note] {LONG}\n> {LONG}\nAfter\n"), 3);
    let rows = screen(&mut fixture, 90, 30);
    let after = rows.iter().position(|row| row.contains("After")).unwrap();
    assert!(after >= 5, "{rows:#?}");
    for row in &rows[..after] {
        assert!(row.trim_start().starts_with("┃   "), "{row:?}");
    }
}

#[test]
fn clicking_a_link_in_a_nested_quote_follows_it_at_any_step() {
    for indent in [0, 1, 3] {
        let mut fixture = quote_app("> > > see [docs](https://example.test) now\n", indent);
        let rows = screen(&mut fixture, 160, 10);
        let row = rows.iter().position(|row| row.contains("docs")).unwrap();
        let x = rows[row].find("docs").map(|byte| rows[row][..byte].chars().count()).unwrap() as u16;
        let rect = fixture.app.state.content_item_rects[0].1;
        let col = crate::ui::content_item_click_col(&fixture.app, 0, rect, rect.x + x + 1, rect.y).unwrap();
        assert_eq!(fixture.app.find_clicked_link_at_col(0, col).as_deref(), Some("https://example.test"), "indent {indent}");
        let before = crate::ui::content_item_click_col(&fixture.app, 0, rect, rect.x + x - 1, rect.y).and_then(|col| fixture.app.find_clicked_link_at_col(0, col));
        assert_eq!(before, None, "indent {indent}: the cell before the link is not the link");
    }
}

/// `(screen row index within the item, x)` of the first cell of `needle` in item `index`'s rows.
fn item_cell(fixture: &GoldenApp, buffer: &Buffer, index: usize, needle: &str) -> (usize, u16, u16) {
    let (_, rect) = fixture.app.state.content_item_rects.iter().copied().find(|(item, _)| *item == index).expect("item on screen");
    for row in 0..rect.height {
        let text: String = (rect.x..rect.x + rect.width).map(|x| buffer[(x, rect.y + row)].symbol().to_string()).collect();
        if let Some(at) = text.find(needle) {
            return (usize::from(row), text[..at].chars().count() as u16, rect.width);
        }
    }
    panic!("{needle:?} is not in item {index}");
}

/// The read-only note view's position mapping (`view_source_position`), used by selection: nested quotes,
/// hidden markup, lists, tasks, tables and headings, all from the item's own rendering.
#[test]
fn the_view_maps_screen_cells_to_source_columns_for_every_kind_of_item() {
    use crate::ui::content::view_source_position;
    let note = "> > nested *em* text\n\nplain **bold** word\n\n- bullet [label](http://x.test) end\n\n- [ ] task `code` here\n\n| a | **b** |\n|---|---|\n| cc | dd ee |\n\n### Third heading\n";
    let mut fixture = quote_app(note, 1);
    let buffer = draw(&mut fixture, 100, 40);
    let find = |fixture: &GoldenApp, needle: &str| {
        let line_of = |item: &crate::app::ContentItem| item.source_line();
        let index = (0..fixture.app.document.content_items.len()).find(|&index| fixture.app.document.content_items.get(index).is_some_and(|item| fixture.app.document().and_then(|document| document.line(line_of(item))).is_some_and(|text| text.contains(needle)))).expect("item");
        (index, item_cell(fixture, &buffer, index, needle))
    };
    let at = |fixture: &GoldenApp, needle: &str, dx: usize| {
        let (index, (row, x, width)) = find(fixture, needle);
        view_source_position(&fixture.app, index, width, row, usize::from(x) + dx).expect("a position")
    };
    // `> > nested *em* text`: the `x` of text is column 18.
    assert_eq!(at(&fixture, "text", 2), (0, 18), "inside nested quotes, after hidden markers");
    assert_eq!(at(&fixture, "em", 1), (0, 13), "italic inside a nested quote");
    assert_eq!(at(&fixture, "bold", 1), (2, 9), "`plain **bold** word`: the `o`");
    assert_eq!(at(&fixture, "end", 1), (4, 33), "`- bullet [label](http://x.test) end`: the `n` of end");
    assert_eq!(at(&fixture, "label", 2), (4, 12), "a link label");
    assert_eq!(at(&fixture, "task", 1), (6, 7), "`- [ ] task`: the `a`");
    assert_eq!(at(&fixture, "code", 1), (6, 13), "code span in a task");
    assert_eq!(at(&fixture, "dd", 1), (10, 8), "table cell: `| cc | dd ee |`");
    assert_eq!(at(&fixture, "ee", 0), (10, 10));
    assert_eq!(at(&fixture, "Third", 2), (12, 6), "`### Third heading`: the `i`");
    // Past the end of a row: the end of the source line.
    let (index, (row, x, width)) = find(&fixture, "plain");
    assert_eq!(view_source_position(&fixture.app, index, width, row, usize::from(x) + 60), Some((2, 19)));
}
