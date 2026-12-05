//! `[ui] tree_style`: the eilmeldung file tree look (selection bar, hover, markers, colours) and the colour roles it
//! shares out to the note, checked on a real frame; and that `classic` still draws the old tree and colours.
use super::*;
use crate::app::{AppDependencies, SidebarItemKind};
use crate::config::{Config, Theme, TreeStyle};
use crate::ui::pane_focus::tint_pane;
use ratatui::backend::TestBackend;
use ratatui::style::{Color, Modifier};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

const ALPHA: &str = "---\ntags: [demo]\nauthor: Someone\n---\n# Heading one\n\n## Heading two\n\n### Heading three\n\nBody text with a [link](https://example.test) and *slanted* words and ==marked== text.\n\n> quoted words\n\n- listed item\n";

struct Fixture {
    app: App,
    root: PathBuf,
    terminal: Terminal<TestBackend>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Fixture {
    fn new(tree_style: TreeStyle) -> Self {
        let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ekphos-treestyle-{}-{id}", std::process::id()));
        let vault = root.join("vault");
        std::fs::create_dir_all(vault.join("Docs")).unwrap();
        std::fs::write(vault.join("Alpha.md"), ALPHA).unwrap();
        std::fs::write(vault.join("Beta.md"), "# Beta\n").unwrap();
        std::fs::write(vault.join("Docs/Inner.md"), "# Inner\n").unwrap();
        let mut config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, frontmatter_hidden: false, ..Default::default() }, ..Default::default() };
        config.ui.tree_style = tree_style;
        let mut app = App::new_injected(config, vault.clone(), None, AppDependencies::headless(root.join("config"), root.join("cache")));
        app.state.show_welcome = false;
        app.state.show_changelog = false;
        app.state.dialog = DialogState::None;
        assert!(app.select_note_by_path(&vault.join("Alpha.md")));
        let mut fixture = Self { app, root, terminal: Terminal::new(TestBackend::new(110, 34)).unwrap() };
        fixture.app.state.focus = Focus::Sidebar;
        fixture.draw();
        fixture
    }

    fn draw(&mut self) {
        self.terminal.draw(|frame| crate::ui::render(frame, &mut self.app)).unwrap();
    }

    fn mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
        handle_mouse_event(&mut self.app, crossterm::event::MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
        self.draw();
    }

    fn cell(&self, x: u16, y: u16) -> &ratatui::buffer::Cell {
        &self.terminal.backend().buffer()[(x, y)]
    }

    fn theme(&self) -> &Theme {
        &self.app.state.theme
    }

    /// Screen row of the sidebar item at `index`.
    fn row_of(&self, index: usize) -> u16 {
        crate::ui::sidebar::sidebar_list_top(self.app.state.sidebar_area) + (index - self.app.vault.sidebar_scroll) as u16
    }

    fn index_of(&self, title: &str) -> usize {
        self.app
            .vault
            .sidebar_items
            .iter()
            .position(|item| match item.kind {
                SidebarItemKind::Note { note_id } => self.app.vault.notes.iter().any(|note| note.id == note_id && note.title == title),
                SidebarItemKind::Folder(_) => item.display_name == title,
            })
            .unwrap_or_else(|| panic!("no sidebar row {title}"))
    }

    /// Screen column of `needle` in a sidebar row's text (`row_text`).
    fn col_in(&self, text: &str, needle: &str) -> u16 {
        self.app.state.sidebar_area.x + text[..text.find(needle).unwrap_or_else(|| panic!("{needle:?} not in {text:?}"))].chars().count() as u16
    }

    fn row_text(&self, y: u16) -> String {
        let area = self.app.state.sidebar_area;
        (area.x..area.right()).map(|x| self.cell(x, y).symbol().to_string()).collect()
    }

    /// Terminal cell of `needle` in the content area.
    fn find(&self, needle: &str) -> (u16, u16) {
        let area = self.app.state.content_area;
        (area.y..area.bottom())
            .find_map(|y| {
                let text: String = (area.x..area.right()).map(|x| self.cell(x, y).symbol().to_string()).collect();
                text.find(needle).map(|byte| (area.x + text[..byte].chars().count() as u16, y))
            })
            .unwrap_or_else(|| panic!("{needle:?} is not in the note"))
    }

    fn fg(&self, needle: &str) -> Color {
        let (x, y) = self.find(needle);
        self.cell(x, y).fg
    }
}

/// The tree columns of one row: from the sidebar's inner left edge to its right edge.
fn bar_cells(fixture: &Fixture, y: u16) -> Vec<(Color, Color)> {
    let area = fixture.app.state.sidebar_area;
    (area.x + 1..area.right() - 1).map(|x| (fixture.cell(x, y).fg, fixture.cell(x, y).bg)).collect()
}

#[test]
fn tree_style_defaults_to_eilmeldung_and_reads_from_the_ui_table() {
    assert_eq!(Config::default().ui.tree_style, TreeStyle::Eilmeldung);
    let classic: Config = toml::from_str("[ui]\ntree_style = \"classic\"\n").unwrap();
    assert_eq!(classic.ui.tree_style, TreeStyle::Classic);
    let eilmeldung: Config = toml::from_str("[ui]\ntree_style = \"eilmeldung\"\nmenu_bar = false\n").unwrap();
    assert_eq!((eilmeldung.ui.tree_style, eilmeldung.ui.menu_bar), (TreeStyle::Eilmeldung, false));
    let saved = toml::to_string_pretty(&classic).unwrap();
    assert!(saved.contains("tree_style = \"classic\""), "{saved}");
    assert!(!toml::to_string_pretty(&Config::default()).unwrap().contains("tree_style"), "the default is not written out");
    assert!(toml::from_str::<Config>("[ui]\ntree_style = \"fancy\"\n").is_err());
}

#[test]
fn the_selected_row_is_a_full_width_accent_bar_with_the_text_knocked_out() {
    let mut fixture = Fixture::new(TreeStyle::Eilmeldung);
    let index = fixture.index_of("Alpha");
    fixture.app.vault.selected_sidebar_index = index;
    fixture.draw();
    let accent = fixture.theme().sidebar.item;
    let y = fixture.row_of(index);
    let cells = bar_cells(&fixture, y);
    assert!(cells.iter().all(|(_, bg)| *bg == accent), "every column of the row is on the accent bar: {cells:?}");
    let name_cell = fixture.cell(fixture.col_in(&fixture.row_text(y), "Alpha") + 1, y);
    assert_eq!(name_cell.bg, accent);
    assert_ne!(name_cell.fg, accent, "the text is knocked out of the bar");
    assert!(name_cell.modifier.contains(Modifier::BOLD));
    let other = fixture.row_of(fixture.index_of("Beta"));
    assert!(bar_cells(&fixture, other).iter().all(|(_, bg)| *bg != accent), "only the selected row is a bar");
}

#[test]
fn an_unfocused_pane_keeps_a_softer_bar_of_the_same_hue() {
    let mut fixture = Fixture::new(TreeStyle::Eilmeldung);
    let index = fixture.index_of("Beta");
    fixture.app.vault.selected_sidebar_index = index;
    fixture.draw();
    let y = fixture.row_of(index);
    let focused = fixture.cell(fixture.app.state.sidebar_area.x + 3, y).bg;
    fixture.app.state.focus = Focus::Content;
    fixture.draw();
    let unfocused = fixture.cell(fixture.app.state.sidebar_area.x + 3, y).bg;
    assert_ne!(unfocused, focused, "softened when the pane is not focused");
    assert_ne!(unfocused, fixture.theme().background, "but still visibly a bar");
    let (Color::Rgb(fr, fg, fb), Color::Rgb(ur, ug, ub), Color::Rgb(br, bg, bb)) = (focused, unfocused, fixture.theme().background) else { panic!("concrete colours") };
    assert!(ur >= br && ug >= bg && ub >= bb && ur <= fr.max(br) && ug <= fg.max(bg) && ub <= fb.max(bb), "between the background and the bar");
    assert!(!fixture.cell(fixture.app.state.sidebar_area.x + 6, y).modifier.contains(Modifier::BOLD), "not bold when unfocused");
}

#[test]
fn the_toolbar_keyboard_focus_still_hides_the_selection() {
    let mut fixture = Fixture::new(TreeStyle::Eilmeldung);
    let index = fixture.index_of("Alpha");
    fixture.app.vault.selected_sidebar_index = index;
    fixture.draw();
    let y = fixture.row_of(index);
    let accent = fixture.theme().sidebar.item;
    assert!(bar_cells(&fixture, y).iter().any(|(_, bg)| *bg == accent));
    fixture.app.state.toolbar.keyboard_focus = Some(crate::app::ToolbarAction::NewFile);
    fixture.draw();
    assert!(bar_cells(&fixture, y).iter().all(|(_, bg)| *bg != accent), "no list row is a bar while the toolbar has the keyboard");
}

#[test]
fn hover_washes_the_row_under_the_pointer_more_faintly_than_the_selection() {
    let mut fixture = Fixture::new(TreeStyle::Eilmeldung);
    let selected = fixture.index_of("Alpha");
    fixture.app.vault.selected_sidebar_index = selected;
    let beta = fixture.index_of("Beta");
    fixture.draw();
    let y = fixture.row_of(beta);
    let plain = bar_cells(&fixture, y);
    assert!(fixture.app.vault.sidebar_hover_row.is_none());
    fixture.mouse(MouseEventKind::Moved, 6, y);
    assert_eq!(fixture.app.vault.sidebar_hover_row, Some(y), "motion over a row records it");
    let hovered = bar_cells(&fixture, y);
    assert!(hovered.iter().all(|(_, bg)| *bg != fixture.theme().background), "the whole row is washed: {hovered:?}");
    assert!(hovered.iter().all(|(_, bg)| *bg != fixture.theme().sidebar.item), "fainter than the selection bar");
    assert_ne!(hovered, plain);
    // Text keeps its own colour on the wash.
    assert_eq!(fixture.cell(fixture.col_in(&fixture.row_text(y), "Beta") + 1, y).fg, fixture.theme().sidebar.item);
    // Moving to another row moves the wash; leaving the tree clears it.
    let docs = fixture.row_of(fixture.index_of("Docs"));
    fixture.mouse(MouseEventKind::Moved, 6, docs);
    assert!(bar_cells(&fixture, y).iter().all(|(_, bg)| *bg == fixture.theme().sidebar.background || *bg == fixture.theme().background || *bg == fixture.theme().focus_bg));
    let content = fixture.app.state.content_area;
    fixture.mouse(MouseEventKind::Moved, content.x + 5, content.y + 3);
    assert_eq!(fixture.app.vault.sidebar_hover_row, None);
    // The selected row stays a bar under the pointer (selection wins over hover).
    let y_selected = fixture.row_of(selected);
    fixture.mouse(MouseEventKind::Moved, 6, y_selected);
    assert!(bar_cells(&fixture, y_selected).iter().all(|(_, bg)| *bg == fixture.theme().sidebar.item));
}

#[test]
fn markers_indent_and_leaf_alignment_follow_the_tree_without_guide_lines() {
    let mut fixture = Fixture::new(TreeStyle::Eilmeldung);
    fixture.app.vault.selected_sidebar_index = fixture.index_of("Beta");
    fixture.draw();
    let root = fixture.row_text(fixture.row_of(0));
    assert!(root.contains("▼ "), "the expanded root: {root:?}");
    let docs = fixture.row_text(fixture.row_of(fixture.index_of("Docs")));
    assert!(docs.contains("▶ ") && docs.contains("Docs"), "a closed folder: {docs:?}");
    let alpha = fixture.row_text(fixture.row_of(fixture.index_of("Alpha")));
    assert!(!alpha.contains('▶') && !alpha.contains('▼'), "a note has no marker: {alpha:?}");
    let marker_col = docs[..docs.find('▶').unwrap()].chars().count();
    let docs_icon_col = marker_col + "▶ ".chars().count();
    let icon_col = alpha.find(crate::ui::icons::NOTE).map(|byte| alpha[..byte].chars().count()).unwrap();
    assert_eq!(icon_col - docs_icon_col, 0, "a note's icon sits under its sibling folder's icon: {alpha:?} / {docs:?}");
    for text in [&root, &docs, &alpha] {
        let text = text.trim_matches('│');
        assert!(!text.contains('│') && !text.contains('├') && !text.contains('└'), "no guide glyphs: {text:?}");
    }
    // Opening the folder moves its marker and shows its note one level in.
    let docs_index = fixture.index_of("Docs");
    fixture.app.vault.selected_sidebar_index = docs_index;
    fixture.app.state.focus = Focus::Sidebar;
    handle_key_event(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)).unwrap();
    fixture.draw();
    let docs = fixture.row_text(fixture.row_of(fixture.index_of("Docs")));
    assert!(docs.contains("▼ ") && !docs.contains('▶'), "an expanded folder: {docs:?}");
    let inner = fixture.row_text(fixture.row_of(fixture.index_of("Inner")));
    let inner_icon = inner.find(crate::ui::icons::NOTE).map(|byte| inner[..byte].chars().count()).unwrap();
    assert_eq!(inner_icon, docs.find('▼').map(|byte| docs[..byte].chars().count()).unwrap() + 4, "one level deeper than the folder's icon: {inner:?}");
}

#[test]
fn folders_and_notes_have_their_own_colours_and_the_folder_count_is_dim_italic() {
    let mut fixture = Fixture::new(TreeStyle::Eilmeldung);
    fixture.app.vault.selected_sidebar_index = fixture.index_of("Alpha");
    fixture.draw();
    let theme = fixture.theme().clone();
    assert_eq!((theme.sidebar.folder, theme.sidebar.item), (theme.secondary, theme.primary), "folders take the secondary accent, notes the primary");
    let docs_y = fixture.row_of(fixture.index_of("Docs"));
    let docs = fixture.row_text(docs_y);
    let x = |text: &str, needle: &str| fixture.app.state.sidebar_area.x + text[..text.find(needle).unwrap()].chars().count() as u16;
    assert_eq!(fixture.cell(x(&docs, "Docs"), docs_y).fg, theme.secondary);
    assert_eq!(fixture.cell(x(&docs, "▶"), docs_y).fg, theme.secondary, "the marker shares the row colour");
    let beta_y = fixture.row_of(fixture.index_of("Beta"));
    let beta = fixture.row_text(beta_y);
    assert_eq!(fixture.cell(x(&beta, "Beta"), beta_y).fg, theme.primary);
    assert_eq!(fixture.cell(x(&beta, crate::ui::icons::NOTE), beta_y).fg, theme.primary, "the note icon keeps its kind colour");
    let count_x = x(&docs, "Docs") + 5;
    assert_eq!(fixture.cell(count_x, docs_y).symbol(), "1", "Docs holds one entry: {docs:?}");
    let modifiers = fixture.cell(count_x, docs_y).modifier;
    assert!(modifiers.contains(Modifier::ITALIC) && modifiers.contains(Modifier::DIM), "{modifiers:?}");
    assert!(!fixture.cell(x(&docs, "Docs"), docs_y).modifier.contains(Modifier::ITALIC));
    let alpha_y = fixture.row_of(fixture.index_of("Alpha"));
    assert!(fixture.cell(x(&fixture.row_text(alpha_y), "Alpha"), alpha_y).modifier.contains(Modifier::BOLD), "the open note is emphasised");
    assert!(!fixture.cell(x(&beta, "Beta"), beta_y).modifier.contains(Modifier::BOLD));
}

#[test]
fn classic_draws_the_old_tree_unchanged() {
    let mut fixture = Fixture::new(TreeStyle::Classic);
    let index = fixture.index_of("Beta");
    fixture.app.vault.selected_sidebar_index = index;
    fixture.draw();
    let theme = fixture.theme().clone();
    let docs = fixture.row_text(fixture.row_of(fixture.index_of("Docs")));
    assert!(docs.contains(crate::ui::icons::CHEVRON_CLOSED) && !docs.contains('▶'), "chevron icons, not triangles: {docs:?}");
    let y = fixture.row_of(index);
    assert!(bar_cells(&fixture, y).iter().all(|(_, bg)| *bg == theme.selection), "the tinted selection row");
    assert_ne!(theme.content.heading2, theme.content.heading1, "per-level heading colours are kept");
    fixture.mouse(MouseEventKind::Moved, 6, fixture.row_of(fixture.index_of("Docs")));
    let docs_y = fixture.row_of(fixture.index_of("Docs"));
    assert!(bar_cells(&fixture, docs_y).iter().all(|(_, bg)| *bg != theme.selection), "classic has no row hover");
    assert_eq!(fixture.fg("Heading two"), theme.content.heading2);
}

#[test]
fn eilmeldung_roles_colour_headings_body_links_quotes_and_metadata() {
    let mut fixture = Fixture::new(TreeStyle::Eilmeldung);
    fixture.app.state.focus = Focus::Content;
    fixture.draw();
    let theme = fixture.theme().clone();
    for heading in ["HEADING ONE", "Heading two", "Heading three"] {
        assert_eq!(fixture.fg(heading), theme.primary, "{heading} shares the primary accent");
    }
    let (x, y) = fixture.find("link");
    assert_eq!(fixture.cell(x, y).fg, theme.primary, "links share the accent with headings");
    assert!(fixture.cell(x, y).modifier.contains(Modifier::UNDERLINED));
    assert_eq!(fixture.fg("Body text"), theme.foreground, "reading text is the foreground");
    assert_eq!(fixture.fg("quoted words"), theme.muted, "quotes are chrome");
    assert_eq!(fixture.fg("Someone"), theme.primary, "frontmatter values share the accent");
    assert_eq!(theme.content.tag, theme.info, "tag chips take the tertiary accent");
}

#[test]
fn the_roles_come_from_each_themes_own_palette_and_classic_keeps_the_theme_as_defined() {
    for name in crate::config::BUNDLED_THEMES {
        let base = Theme::from_name_in(name, std::path::Path::new("/nonexistent-ekphos-themes"));
        let styled = Theme::from_name_styled_in(name, std::path::Path::new("/nonexistent-ekphos-themes"), TreeStyle::Eilmeldung);
        assert_eq!((styled.content.heading1, styled.content.link, styled.content.list_marker, styled.statusbar.brand), (base.primary, base.primary, base.primary, base.primary), "{name}");
        assert_eq!((styled.content.text, styled.content.blockquote, styled.sidebar.folder), (base.foreground, base.muted, base.secondary), "{name}");
        assert_eq!((styled.background, styled.selection, styled.content.code_background, styled.error), (base.background, base.selection, base.content.code_background, base.error), "{name}: backgrounds and semantics stay");
        let classic = Theme::from_name_styled_in(name, std::path::Path::new("/nonexistent-ekphos-themes"), TreeStyle::Classic);
        assert_eq!((classic.content.heading2, classic.content.link, classic.sidebar.folder), (base.content.heading2, base.content.link, base.sidebar.folder), "{name}");
    }
}

#[test]
fn the_eilmeldung_theme_loads_is_listed_and_cycles_in_the_theme_picker() {
    let themes = crate::config::ThemeFile::list_available_in(std::path::Path::new("/nonexistent-ekphos-themes"));
    assert!(themes.iter().any(|entry| entry.name == "eilmeldung" && entry.bundled));
    let theme = Theme::from_name_in("eilmeldung", std::path::Path::new("/nonexistent-ekphos-themes"));
    assert_ne!(theme.primary, Theme::default().primary, "the real eilmeldung file loaded, not the fallback");
    assert_eq!((theme.content.heading1, theme.content.heading4, theme.content.link), (theme.primary, theme.primary, theme.primary), "its file already shares one accent");
    assert_eq!(theme.sidebar.folder, theme.secondary);
    let mut fixture = Fixture::new(TreeStyle::Classic);
    fixture.app.open_theme_selector();
    let count = fixture.app.state.theme_picker.as_ref().unwrap().themes.len();
    let target = fixture.app.state.theme_picker.as_ref().unwrap().themes.iter().position(|entry| entry.name == "eilmeldung").unwrap();
    let start = fixture.app.state.theme_picker.as_ref().unwrap().selected;
    for _ in 0..(target + count - start) % count {
        fixture.app.theme_selector_select_next();
    }
    assert_eq!(fixture.app.state.theme.primary, theme.primary, "stepping onto it previews it");
    fixture.app.theme_selector_select_next();
    assert_ne!(fixture.app.state.theme.primary, theme.primary, "and stepping past it moves on, wrapping round the list");
}

#[test]
fn the_pane_tint_leaves_the_selection_bar_and_the_hover_wash_alone() {
    let mut fixture = Fixture::new(TreeStyle::Eilmeldung);
    let alpha = fixture.index_of("Alpha");
    fixture.app.vault.selected_sidebar_index = alpha;
    let beta = fixture.index_of("Beta");
    fixture.draw();
    let hover_y = fixture.row_of(beta);
    fixture.mouse(MouseEventKind::Moved, 6, hover_y);
    let area = fixture.app.state.sidebar_area;
    let theme = fixture.theme().clone();
    let mut buffer = fixture.terminal.backend().buffer().clone();
    let before: Vec<Color> = (area.x + 2..area.right() - 2).map(|x| buffer[(x, hover_y)].bg).collect();
    let bar_y = fixture.row_of(alpha);
    tint_pane(&mut buffer, area, fixture.app.state.config.style, &theme, 1.0);
    assert_eq!((area.x + 2..area.right() - 2).map(|x| buffer[(x, hover_y)].bg).collect::<Vec<_>>(), before, "the hover wash survives the tint");
    assert!((area.x + 2..area.right() - 2).all(|x| buffer[(x, bar_y)].bg == theme.sidebar.item), "the selection bar survives the tint");
}

#[test]
fn highlights_and_the_editor_line_highlight_keep_their_backgrounds_with_the_derived_colours() {
    let mut fixture = Fixture::new(TreeStyle::Eilmeldung);
    fixture.app.state.focus = Focus::Content;
    fixture.draw();
    let theme = fixture.theme().clone();
    let (x, y) = fixture.find("marked");
    assert_eq!(fixture.cell(x, y).bg, theme.highlight_bg(crate::app::HighlightColor::Yellow), "a highlight keeps its own background");
    assert_eq!(fixture.cell(x, y).fg, theme.content.text, "and its text takes the derived body colour");
    fixture.app.enter_edit_mode();
    fixture.draw();
    let area = fixture.app.editor.editor_area;
    let active = (area.y..area.bottom()).any(|row| (area.x..area.right()).any(|col| fixture.cell(col, row).bg == theme.editor.active_line_bg));
    assert!(active, "the cursor line is still drawn on its own background");
}
