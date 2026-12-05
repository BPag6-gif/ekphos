//! Big headings through the whole note view: layout heights, the buffer cells, scrolling and clipping.
use super::tests::GoldenApp;
use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::{backend::TestBackend, Terminal};

/// Draw one frame and return the frame's own buffer (the TestBackend's copy drops `Skip` cells, which ratatui
/// never writes, and with them the diff options this module checks).
fn draw(fixture: &mut GoldenApp, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| super::render(frame, &mut fixture.app)).unwrap().buffer.clone()
}

/// Rows the menu bar takes above the panes (the fixtures draw it, as the app does by default).
const MENU_BAR_ROWS: u16 = 1;
/// The tab bar above the content pane takes one more row.
const TAB_BAR_ROWS: u16 = 1;

fn big_app(content: &str) -> GoldenApp {
    let mut fixture = GoldenApp::with_content(content);
    fixture.app.state.big_text_supported = true;
    fixture
}

fn row_text(buffer: &Buffer, y: u16) -> String {
    (0..buffer.area.width).map(|x| buffer[(x, y)].symbol().to_string()).collect()
}

/// `(x, y)` of every first cell of a big line.
fn big_cells(buffer: &Buffer) -> Vec<(u16, u16)> {
    let mut found = Vec::new();
    for y in 0..buffer.area.height {
        for x in 0..buffer.area.width {
            if matches!(buffer[(x, y)].diff_option, CellDiffOption::ForcedWidth(_)) {
                found.push((x, y));
            }
        }
    }
    found
}

/// The `(item index, rect)` of the item whose first row is `y`.
fn item_rect_at(fixture: &GoldenApp, y: u16) -> Option<(usize, ratatui::layout::Rect)> {
    fixture.app.state.content_item_rects.iter().copied().find(|(_, rect)| rect.y == y)
}

fn wheel_down(fixture: &mut GoldenApp, buffer_size: (u16, u16)) -> Buffer {
    fixture.app.document.content_wheel.push(true);
    fixture.app.document.content_viewport_pinned = true;
    draw(fixture, buffer_size.0, buffer_size.1)
}

#[test]
fn an_h1_takes_three_rows_with_the_escape_in_its_first_cell_and_the_block_skipped() {
    let mut fixture = big_app("# Big title\n\nbody one\n");
    let buffer = draw(&mut fixture, 100, 16);
    let cells = big_cells(&buffer);
    assert_eq!(cells.len(), 1, "one big line");
    let (x, y) = cells[0];
    let first = &buffer[(x, y)];
    assert!(first.symbol().contains("\x1b]66;s=3;Big title\x1b\\"), "{:?}", first.symbol());
    assert_eq!(first.fg, fixture.app.state.theme.content.heading1, "heading colour");
    assert!(first.modifier.contains(ratatui::style::Modifier::BOLD));
    let CellDiffOption::ForcedWidth(width) = first.diff_option else { unreachable!() };
    assert_eq!(width.get(), 3 * "Big title".len() as u16, "3 cells per character at H1");
    for row in 0..3 {
        for column in 0..width.get() {
            if (row, column) != (0, 0) {
                assert_eq!(buffer[(x + column, y + row)].diff_option, CellDiffOption::Skip, "({column},{row})");
            }
        }
    }
    // The markers stay normal size on the first row, the item is exactly three rows, the next item follows.
    assert!(row_text(&buffer, y).contains("▼ "), "fold marker");
    assert_eq!(item_rect_at(&fixture, y).map(|(index, rect)| (index, rect.height)), Some((0, 3)));
    assert_eq!(item_rect_at(&fixture, y + 3).map(|(index, _)| index), Some(1), "next item directly below");
    assert!(row_text(&buffer, y + 4).contains("body one"), "{}", row_text(&buffer, y + 4));
}

#[test]
fn h1_to_h3_use_their_own_scale_and_theme_colour_and_h4_to_h6_stay_normal_size() {
    let note = "# One\n\n## Two\n\n### Three\n\n#### Four\n\n##### Five\n\n###### Six\n";
    let mut fixture = big_app(note);
    let buffer = draw(&mut fixture, 100, 40);
    let theme = fixture.app.state.theme.clone();
    let cells = big_cells(&buffer);
    assert_eq!(cells.len(), 3, "only H1-H3 are big");
    let metadata = ["s=3;One", "s=3:n=3:d=4:w=", "s=2:n=3:d=4:w="];
    let colours = [theme.content.heading1, theme.content.heading2, theme.content.heading3];
    let rows = [3u16, 3, 2];
    for (index, (x, y)) in cells.iter().enumerate() {
        let cell = &buffer[(*x, *y)];
        assert!(cell.symbol().contains(&format!("\x1b]66;{}", metadata[index])), "level {}: {:?}", index + 1, cell.symbol());
        assert_eq!(cell.fg, colours[index], "level {}", index + 1);
        assert_eq!(item_rect_at(&fixture, *y).map(|(_, rect)| rect.height), Some(rows[index]), "level {} item height", index + 1);
    }
    // H4-H6: one row each, plain text in the ordinary heading style, no escape anywhere in their rows.
    for (word, height) in [("Four", 1u16), ("Five", 1), ("Six", 1)] {
        let y = (0..40).find(|y| row_text(&buffer, *y).contains(word)).unwrap_or_else(|| panic!("{word} not drawn as plain text"));
        assert_eq!(item_rect_at(&fixture, y).map(|(_, rect)| rect.height), Some(height), "{word}");
        assert!(!row_text(&buffer, y).contains('\x1b'), "{word}");
    }
    let four_y = (0..40).find(|y| row_text(&buffer, *y).contains("Four")).unwrap();
    let four = (0..100).map(|x| &buffer[(x, four_y)]).find(|cell| cell.symbol() == "F").unwrap();
    assert_eq!(four.fg, theme.content.heading4, "H4 keeps its accent colour");
    assert!(four.modifier.contains(ratatui::style::Modifier::BOLD), "H4 is bold");
}

#[test]
fn rendered_heights_match_the_layout_rows_for_every_level() {
    let note = "# One\n## Two\n### Three\n#### Four\n##### Five\n###### Six\nbody\n";
    let mut fixture = big_app(note);
    draw(&mut fixture, 100, 40);
    let heights: Vec<u16> = (0..7).map(|index| fixture.app.state.content_item_rects.iter().find(|(item, _)| *item == index).map(|(_, rect)| rect.height).unwrap()).collect();
    assert_eq!(heights, vec![3, 3, 2, 1, 1, 1, 1]);
    let ys: Vec<u16> = (0..7).map(|index| fixture.app.state.content_item_rects.iter().find(|(item, _)| *item == index).map(|(_, rect)| rect.y).unwrap()).collect();
    assert!(ys.windows(2).zip(&heights).all(|(pair, height)| pair[1] == pair[0] + height), "items are stacked with no gaps: {ys:?}");
}

#[test]
fn a_click_on_any_row_of_a_big_heading_hits_its_item() {
    let mut fixture = big_app("# One\n\nbody\n");
    draw(&mut fixture, 100, 20);
    let (_, rect) = item_rect_at(&fixture, fixture.app.state.content_area.y).unwrap();
    assert_eq!(rect.height, 3);
    let hit = |y: u16| fixture.app.state.content_item_rects.iter().find(|(_, r)| r.y <= y && y < r.y + r.height).map(|(index, _)| *index);
    for row in 0..3 {
        assert_eq!(hit(rect.y + row), Some(0), "row {row} of the heading");
    }
    assert_eq!(hit(rect.y + 3), Some(1));
}

#[test]
fn unsupported_or_disabled_leaves_headings_at_normal_size() {
    let note = "# Big title\n\nbody\n";
    let mut off = GoldenApp::with_content(note);
    let buffer = draw(&mut off, 100, 16);
    assert!(big_cells(&buffer).is_empty());
    assert_eq!(item_rect_at(&off, MENU_BAR_ROWS + TAB_BAR_ROWS + 1).map(|(_, rect)| rect.height), Some(1));
    assert!(row_text(&buffer, MENU_BAR_ROWS + TAB_BAR_ROWS + 1).contains("BIG TITLE"));
    assert!(!(0..16).any(|y| row_text(&buffer, y).contains('\x1b')), "no escape may reach a terminal that lacks the protocol");
    let mut disabled = big_app(note);
    disabled.app.state.config.general.big_headings = false;
    let buffer = draw(&mut disabled, 100, 16);
    assert!(big_cells(&buffer).is_empty());
    assert!(row_text(&buffer, MENU_BAR_ROWS + TAB_BAR_ROWS + 1).contains("BIG TITLE"));
}

#[test]
fn toggling_the_setting_re_measures_cached_heights() {
    let mut fixture = big_app("# Big title\n\nbody\n");
    draw(&mut fixture, 100, 16);
    assert_eq!(item_rect_at(&fixture, MENU_BAR_ROWS + TAB_BAR_ROWS + 1).map(|(_, rect)| rect.height), Some(3));
    fixture.app.state.config.general.big_headings = false;
    let buffer = draw(&mut fixture, 100, 16);
    assert_eq!(item_rect_at(&fixture, MENU_BAR_ROWS + TAB_BAR_ROWS + 1).map(|(_, rect)| rect.height), Some(1));
    assert!(big_cells(&buffer).is_empty());
    fixture.app.state.config.general.big_headings = true;
    let buffer = draw(&mut fixture, 100, 16);
    assert_eq!(item_rect_at(&fixture, MENU_BAR_ROWS + TAB_BAR_ROWS + 1).map(|(_, rect)| rect.height), Some(3));
    assert_eq!(big_cells(&buffer).len(), 1);
}

#[test]
fn a_long_heading_wraps_into_more_three_row_lines_and_the_item_height_matches() {
    let title = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda";
    let mut fixture = big_app(&format!("# {title}\n\nafter\n"));
    let buffer = draw(&mut fixture, 60, 40);
    let cells = big_cells(&buffer);
    assert!(cells.len() >= 3, "wrapped into several big lines: {}", cells.len());
    let (_, rect) = item_rect_at(&fixture, cells[0].1).unwrap();
    assert_eq!(rect.height as usize, cells.len() * 3, "layout height = 3 rows per big line");
    assert!(cells.windows(2).all(|pair| pair[1].1 == pair[0].1 + 3), "lines are stacked three rows apart");
    let next = item_rect_at(&fixture, rect.y + rect.height).expect("the blank item follows directly");
    assert_eq!(next.0, 1);
    let joined: String = cells.iter().map(|(x, y)| buffer[(*x, *y)].symbol().to_string()).collect::<Vec<_>>().join(" ");
    for word in title.split(' ') {
        assert!(joined.contains(word), "{word} missing from {joined:?}");
    }
    // An H3 wraps into two-row lines.
    let mut fixture = big_app(&format!("### {title}\n\nafter\n"));
    let buffer = draw(&mut fixture, 60, 40);
    let cells = big_cells(&buffer);
    assert!(cells.len() >= 2);
    let (_, rect) = item_rect_at(&fixture, cells[0].1).unwrap();
    assert_eq!(rect.height as usize, cells.len() * 2);
    assert!(cells.windows(2).all(|pair| pair[1].1 == pair[0].1 + 2));
}

#[test]
fn a_heading_scrolled_partly_off_the_top_is_drawn_at_normal_size_in_the_rows_left() {
    let body: String = (0..30).map(|index| format!("line {index}\n")).collect();
    let mut fixture = big_app(&format!("# Big title\n{body}"));
    let buffer = draw(&mut fixture, 100, 16);
    assert_eq!(big_cells(&buffer).len(), 1);
    let top = fixture.app.state.content_area.y;
    assert_eq!(fixture.app.state.content_top_clip, 0);
    // Each wheel notch moves exactly one row: with 1 or 2 of its 3 rows scrolled off the heading falls back to
    // normal size in the rows that are left.
    for clip in 1..=2u16 {
        let buffer = wheel_down(&mut fixture, (100, 16));
        assert_eq!(fixture.app.state.content_top_clip, clip, "one notch = one row");
        assert!(big_cells(&buffer).is_empty(), "a clipped heading must not use the multicell glyph (clip {clip})");
        assert!(row_text(&buffer, top).contains("BIG TITLE"), "normal-size heading in the first visible row: {}", row_text(&buffer, top));
        assert!(row_text(&buffer, top + 3 - clip).contains("line 0"), "the next item follows right after (clip {clip})");
    }
    // The third notch scrolls the heading away completely.
    let buffer = wheel_down(&mut fixture, (100, 16));
    assert_eq!(fixture.app.state.content_top_clip, 0);
    assert_eq!(fixture.app.document.content_scroll_offset, 2, "viewport top moved to the next item");
    assert!(big_cells(&buffer).is_empty());
    assert!(row_text(&buffer, top).contains("line 0"));
}

#[test]
fn a_heading_cut_by_the_bottom_edge_is_drawn_at_normal_size_and_big_again_once_it_fits() {
    let mut probe = big_app("x\n");
    draw(&mut probe, 100, 16);
    let view_h = probe.app.state.content_area.height as usize;
    let before: String = (0..view_h - 1).map(|index| format!("line {index}\n")).collect();
    let mut fixture = big_app(&format!("{before}# Edge case\nafter one\nafter two\n"));
    let buffer = draw(&mut fixture, 100, 16);
    let last = fixture.app.state.content_area.bottom() - 1;
    assert!(big_cells(&buffer).is_empty(), "only one of its three rows is visible");
    assert!(row_text(&buffer, last).contains("EDGE CASE"), "{}", row_text(&buffer, last));
    // One notch: two of three rows visible, still normal size.
    let buffer = wheel_down(&mut fixture, (100, 16));
    assert!(big_cells(&buffer).is_empty(), "two of three rows are not enough");
    assert!(row_text(&buffer, last - 1).contains("EDGE CASE"), "{}", row_text(&buffer, last - 1));
    // A second notch brings all three rows in: now it is big.
    let buffer = wheel_down(&mut fixture, (100, 16));
    assert_eq!(big_cells(&buffer).len(), 1, "fully visible again");
    assert_eq!(big_cells(&buffer)[0].1, last - 2, "its three rows end at the bottom of the view");
}

#[test]
fn an_h3_is_clipped_at_two_rows_not_three() {
    let mut probe = big_app("x\n");
    draw(&mut probe, 100, 16);
    let view_h = probe.app.state.content_area.height as usize;
    let before: String = (0..view_h - 1).map(|index| format!("line {index}\n")).collect();
    let mut fixture = big_app(&format!("{before}### Edge case\nafter one\nafter two\n"));
    let buffer = draw(&mut fixture, 100, 16);
    let last = fixture.app.state.content_area.bottom() - 1;
    assert!(big_cells(&buffer).is_empty(), "one of two rows visible");
    let buffer = wheel_down(&mut fixture, (100, 16));
    assert_eq!(big_cells(&buffer).len(), 1, "both rows visible: big");
    assert_eq!(big_cells(&buffer)[0].1, last - 1);
}

#[test]
fn control_characters_in_a_heading_never_reach_the_terminal_as_escapes() {
    let mut fixture = big_app("# a\u{1b}]0;pwned\u{7}b\n\nbody\n");
    let buffer = draw(&mut fixture, 100, 16);
    let (x, y) = big_cells(&buffer)[0];
    let symbol = buffer[(x, y)].symbol().to_string();
    assert_eq!(symbol.matches('\x07').count(), 0, "{symbol:?}");
    assert_eq!(symbol.matches("\x1b]").count(), 1, "exactly the one OSC 66 chunk: {symbol:?}");
}
