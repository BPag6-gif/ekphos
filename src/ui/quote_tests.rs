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
