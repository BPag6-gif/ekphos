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
fn a_heading_takes_two_rows_with_the_escape_in_its_first_cell_and_the_block_skipped() {
    let mut fixture = big_app("# Big title\n\nbody one\n");
    let buffer = draw(&mut fixture, 100, 16);
    let cells = big_cells(&buffer);
    assert_eq!(cells.len(), 1, "one big line");
    let (x, y) = cells[0];
    let first = &buffer[(x, y)];
    assert!(first.symbol().contains("\x1b]66;s=2;Big title\x1b\\"), "{:?}", first.symbol());
    assert_eq!(first.fg, fixture.app.state.theme.content.heading1, "heading colour");
    assert!(first.modifier.contains(ratatui::style::Modifier::BOLD));
    let CellDiffOption::ForcedWidth(width) = first.diff_option else { unreachable!() };
    assert_eq!(width.get(), 2 * "Big title".len() as u16, "2 cells per character at H1");
    for row in 0..2 {
        for column in 0..width.get() {
            if (row, column) != (0, 0) {
                assert_eq!(buffer[(x + column, y + row)].diff_option, CellDiffOption::Skip, "({column},{row})");
            }
        }
    }
    // The markers stay normal size on the first row, the item is exactly two rows, the next item follows.
    assert!(row_text(&buffer, y).contains("▼ "), "fold marker");
    assert_eq!(item_rect_at(&fixture, y).map(|(index, rect)| (index, rect.height)), Some((0, 2)));
    assert_eq!(item_rect_at(&fixture, y + 2).map(|(index, _)| index), Some(1), "next item directly below");
    assert!(row_text(&buffer, y + 3).contains("body one"), "{}", row_text(&buffer, y + 3));
}

#[test]
fn each_level_uses_its_own_scale_and_keeps_its_theme_colour() {
    let note = "# One\n\n## Two\n\n### Three\n\n#### Four\n\n##### Five\n\n###### Six\n";
    let mut fixture = big_app(note);
    let buffer = draw(&mut fixture, 100, 40);
    let theme = fixture.app.state.theme.clone();
    let cells = big_cells(&buffer);
    assert_eq!(cells.len(), 6);
    let metadata = ["s=2;One", "s=2:n=7:d=8:w=", "s=2:n=3:d=4:w=", "s=2:n=5:d=8:w=", "s=2:n=4:d=7:w=", "s=2:n=1:d=2:w="];
    let colours = [theme.content.heading1, theme.content.heading2, theme.content.heading3, theme.content.heading4, theme.content.heading4, theme.content.text];
    for (index, (x, y)) in cells.iter().enumerate() {
        let cell = &buffer[(*x, *y)];
        assert!(cell.symbol().contains(&format!("\x1b]66;{}", metadata[index])), "level {}: {:?}", index + 1, cell.symbol());
        assert_eq!(cell.fg, colours[index], "level {}", index + 1);
    }
    assert!(buffer[(cells[5].0, cells[5].1)].modifier.contains(ratatui::style::Modifier::ITALIC), "H6 stays italic");
}

#[test]
fn unsupported_or_disabled_leaves_headings_at_normal_size() {
    let note = "# Big title\n\nbody\n";
    let mut off = GoldenApp::with_content(note);
    let buffer = draw(&mut off, 100, 16);
    assert!(big_cells(&buffer).is_empty());
    assert_eq!(item_rect_at(&off, 1).map(|(_, rect)| rect.height), Some(1));
    assert!(row_text(&buffer, 1).contains("BIG TITLE"));
    assert!(!(0..16).any(|y| row_text(&buffer, y).contains('\x1b')), "no escape may reach a terminal that lacks the protocol");
    let mut disabled = big_app(note);
    disabled.app.state.config.general.big_headings = false;
    let buffer = draw(&mut disabled, 100, 16);
    assert!(big_cells(&buffer).is_empty());
    assert!(row_text(&buffer, 1).contains("BIG TITLE"));
}

#[test]
fn toggling_the_setting_re_measures_cached_heights() {
    let mut fixture = big_app("# Big title\n\nbody\n");
    draw(&mut fixture, 100, 16);
    assert_eq!(item_rect_at(&fixture, 1).map(|(_, rect)| rect.height), Some(2));
    fixture.app.state.config.general.big_headings = false;
    let buffer = draw(&mut fixture, 100, 16);
    assert_eq!(item_rect_at(&fixture, 1).map(|(_, rect)| rect.height), Some(1));
    assert!(big_cells(&buffer).is_empty());
    fixture.app.state.config.general.big_headings = true;
    let buffer = draw(&mut fixture, 100, 16);
    assert_eq!(item_rect_at(&fixture, 1).map(|(_, rect)| rect.height), Some(2));
    assert_eq!(big_cells(&buffer).len(), 1);
}

#[test]
fn a_long_heading_wraps_into_more_two_row_lines_and_the_item_height_matches() {
    let title = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda";
    let mut fixture = big_app(&format!("# {title}\n\nafter\n"));
    let buffer = draw(&mut fixture, 60, 30);
    let cells = big_cells(&buffer);
    assert!(cells.len() >= 3, "wrapped into several big lines: {}", cells.len());
    let (_, rect) = item_rect_at(&fixture, cells[0].1).unwrap();
    assert_eq!(rect.height as usize, cells.len() * 2, "layout height = 2 rows per big line");
    assert!(cells.windows(2).all(|pair| pair[1].1 == pair[0].1 + 2), "lines are stacked two rows apart");
    let next = item_rect_at(&fixture, rect.y + rect.height).expect("the blank item follows directly");
    assert_eq!(next.0, 1);
    let joined: String = cells.iter().map(|(x, y)| buffer[(*x, *y)].symbol().to_string()).collect::<Vec<_>>().join(" ");
    for word in title.split(' ') {
        assert!(joined.contains(word), "{word} missing from {joined:?}");
    }
}

#[test]
fn a_heading_scrolled_partly_off_the_top_is_drawn_at_normal_size_in_the_rows_left() {
    let body: String = (0..30).map(|index| format!("line {index}\n")).collect();
    let mut fixture = big_app(&format!("# Big title\n{body}"));
    let buffer = draw(&mut fixture, 100, 16);
    assert_eq!(big_cells(&buffer).len(), 1);
    let top = fixture.app.state.content_area.y;
    assert_eq!(fixture.app.state.content_top_clip, 0);
    // One wheel notch moves exactly one row: the heading loses its first row and falls back to normal size.
    let buffer = wheel_down(&mut fixture, (100, 16));
    assert_eq!(fixture.app.state.content_top_clip, 1, "one notch = one row");
    assert!(big_cells(&buffer).is_empty(), "a clipped heading must not use the multicell glyph");
    assert!(row_text(&buffer, top).contains("BIG TITLE"), "normal-size heading in the first visible row: {}", row_text(&buffer, top));
    assert!(row_text(&buffer, top + 1).contains("line 0"), "the next item follows right after");
    // The second notch scrolls the heading away completely.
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
    assert!(big_cells(&buffer).is_empty(), "only one of its two rows is visible");
    assert!(row_text(&buffer, last).contains("EDGE CASE"), "{}", row_text(&buffer, last));
    // Scrolling one row brings both rows in: now it is big.
    let buffer = wheel_down(&mut fixture, (100, 16));
    assert_eq!(big_cells(&buffer).len(), 1, "fully visible again");
    assert_eq!(big_cells(&buffer)[0].1, last - 1, "its two rows end at the bottom of the view");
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
