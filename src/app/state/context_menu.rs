//! Right-click context menus, app-wide.
//!
//! One menu system serves every pane. What a right-click (or the menu key) offers depends only on what is under
//! the pointer: [`App::context_target_at`] turns the position into a [`ContextTarget`] and [`context_items`] turns
//! the target into the items that are usable there. Items that could not work are left out, never greyed out.
//! Running an item is the event handler's job (`event::handler::context_menu`); the facts it needs (paths,
//! properties, duplicating, revealing) live here.
use super::*;
use crate::ui::regions::{ContentHit, Target};
use ratatui::layout::Rect;
use std::path::Path;

/// What the pointer is over when a context menu is requested. Carries every fact [`context_items`] needs, so the
/// item lists can be tested without an `App`.
#[derive(Debug, Clone, PartialEq)]
pub enum ContextTarget {
    /// A note, base or canvas row in the sidebar.
    SidebarNote { index: usize, kind: crate::vault::VaultFileKind },
    /// A folder row in the sidebar. `can_paste`: the cut item can move into it.
    SidebarFolder { index: usize, is_root: bool, can_paste: bool, can_design: bool },
    /// Empty sidebar space: acts on the vault root.
    SidebarBlank { can_paste: bool, can_design: bool },
    ContentLink { item: usize, url: String },
    ContentWiki { item: usize, target: String, heading: Option<String>, is_valid: bool },
    ContentImage { item: usize, path: String },
    ContentDiagram { item: usize },
    ContentTask { item: usize },
    /// A heading, foldable callout or `<details>` block; `folded` is its current state.
    ContentFold { item: usize, folded: bool },
    ContentProse { item: usize },
    /// A line (prose or task) of a read-only document: nothing that edits is offered.
    ContentLine { item: usize },
    /// A cell of the open spreadsheet, at `(row, column)`: the menu copies the selected cells.
    SheetCells { row: usize, column: usize },
    /// Any of the content targets above, over text that is selected: the same menu with Copy first.
    ContentSelected(Box<ContextTarget>),
    /// The text editor. `link` is the external URL under the pointer, if any.
    Editor { has_selection: bool, can_paste: bool, link: Option<String> },
    /// An outline row. `fold` is `Some(folded)` when the heading can be folded.
    OutlineItem { index: usize, fold: Option<bool> },
    /// Any note or editor target where highlights apply: the selection can be highlighted (`can_highlight`)
    /// and/or a highlight is under the pointer (`annotation`). Its items come before `inner`'s.
    Annotatable { inner: Box<ContextTarget>, can_highlight: bool, annotation: Option<AnnotationFacts> },
    /// The colour choices: for a new highlight of the selection (`annotation` `None`) or to recolour one.
    HighlightColors { annotation: Option<AnnotationRef> },
    /// A tab of the tab bar. The flags say which of the close items would do anything.
    Tab { index: usize, pinned: bool, can_close: bool, can_close_others: bool, can_close_right: bool },
}

/// What the menu needs to know about the highlight under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnnotationFacts {
    pub annotation: AnnotationRef,
    pub has_comment: bool,
}

/// What choosing a menu item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextAction {
    Open,
    OpenInEditor,
    Rename,
    Duplicate,
    Cut,
    Paste,
    CopyPath,
    Reveal,
    Properties,
    Delete,
    NewNote,
    NewFolder,
    /// Developer mode only: a new design file.
    NewDesign,
    OpenLink,
    CopyLink,
    CreateNote,
    OpenImage,
    OpenDiagram,
    CopyDiagramSource,
    ToggleTask,
    ToggleFold,
    EditHere,
    CopyLine,
    /// Copy the selected cells of a spreadsheet as tab-separated text.
    CopyCells,
    EditorCut,
    EditorCopy,
    /// Copy the selected text of the rendered note (its Markdown source).
    CopySelection,
    EditorPaste,
    EditorSelectAll,
    GoToHeading,
    /// Highlight the selection in yellow.
    Highlight,
    /// Open the colour choices for highlighting the selection.
    HighlightColor,
    /// Highlight the selection and open the comment box.
    HighlightAndComment,
    /// Open the comment box on the highlight under the pointer.
    EditComment,
    /// Open the colour choices for the highlight under the pointer.
    ChangeColor,
    RemoveHighlight,
    CopyComment,
    /// One of the colour choices.
    PickColor(HighlightColor),
    TabClose,
    TabCloseOthers,
    TabCloseRight,
    /// Pin an unpinned tab, unpin a pinned one.
    TabTogglePin,
    TabCopyPath,
    /// Select the tab's file in the file tree.
    TabReveal,
}

/// One row of a context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextItem {
    pub action: ContextAction,
    pub label: &'static str,
    /// A colour swatch drawn before the label (highlight colours).
    pub swatch: Option<HighlightColor>,
}

const fn item(action: ContextAction, label: &'static str) -> ContextItem {
    ContextItem { action, label, swatch: None }
}

/// The highlight items for an [`ContextTarget::Annotatable`] target.
fn annotation_items(can_highlight: bool, annotation: Option<AnnotationFacts>) -> Vec<ContextItem> {
    use ContextAction as A;
    let mut items = Vec::new();
    if can_highlight {
        items.extend([item(A::Highlight, "Highlight"), item(A::HighlightColor, "Highlight colour ›"), item(A::HighlightAndComment, "Highlight and comment…")]);
    }
    if let Some(facts) = annotation {
        items.push(item(A::EditComment, if facts.has_comment { "Edit comment…" } else { "Add comment…" }));
        items.push(item(A::ChangeColor, "Change colour ›"));
        if facts.has_comment {
            items.push(item(A::CopyComment, "Copy comment"));
        }
        items.push(item(A::RemoveHighlight, "Remove highlight"));
    }
    items
}

/// The platform's name for revealing a file in its file manager.
pub const REVEAL_LABEL: &str = if cfg!(target_os = "macos") {
    "Reveal in Finder"
} else if cfg!(target_os = "windows") {
    "Show in Explorer"
} else {
    "Show in file manager"
};

/// The items a context menu on `target` offers, top to bottom. Only items that can actually run there appear.
pub fn context_items(target: &ContextTarget) -> Vec<ContextItem> {
    use ContextAction as A;
    match target {
        ContextTarget::SidebarNote { kind, .. } => {
            let mut items = vec![item(A::Open, "Open")];
            if *kind == crate::vault::VaultFileKind::Markdown {
                items.push(item(A::OpenInEditor, "Open in editor"));
            }
            items.extend([item(A::Rename, "Rename"), item(A::Duplicate, "Duplicate")]);
            // A Word document or spreadsheet cannot be moved (Move rewrites wiki links, which are Markdown-only).
            if !kind.is_read_only() {
                items.push(item(A::Cut, "Move (cut)"));
            }
            items.extend([item(A::CopyPath, "Copy path"), item(A::Reveal, REVEAL_LABEL), item(A::Properties, "Properties"), item(A::Delete, "Delete")]);
            items
        }
        ContextTarget::SidebarFolder { is_root, can_paste, can_design, .. } => {
            let mut items = vec![item(A::NewNote, "New note here"), item(A::NewFolder, "New folder here")];
            if *can_design {
                items.push(item(A::NewDesign, "New design here"));
            }
            if !is_root {
                items.extend([item(A::Rename, "Rename"), item(A::Cut, "Move (cut)")]);
            }
            if *can_paste {
                items.push(item(A::Paste, "Paste"));
            }
            items.extend([item(A::CopyPath, "Copy path"), item(A::Reveal, REVEAL_LABEL), item(A::Properties, "Properties")]);
            if !is_root {
                items.push(item(A::Delete, "Delete"));
            }
            items
        }
        ContextTarget::SidebarBlank { can_paste, can_design } => {
            let mut items = vec![item(A::NewNote, "New note"), item(A::NewFolder, "New folder")];
            if *can_design {
                items.push(item(A::NewDesign, "New design"));
            }
            if *can_paste {
                items.push(item(A::Paste, "Paste"));
            }
            items
        }
        ContextTarget::ContentLink { .. } => vec![item(A::OpenLink, "Open"), item(A::CopyLink, "Copy link")],
        ContextTarget::ContentWiki { is_valid, .. } => {
            let first = if *is_valid { item(A::OpenLink, "Open") } else { item(A::CreateNote, "Create note") };
            vec![first, item(A::CopyLink, "Copy link")]
        }
        ContextTarget::ContentImage { .. } => vec![item(A::OpenImage, "Open"), item(A::CopyPath, "Copy path")],
        ContextTarget::ContentDiagram { .. } => vec![item(A::OpenDiagram, "Open viewer"), item(A::CopyDiagramSource, "Copy source")],
        ContextTarget::ContentTask { .. } => vec![item(A::ToggleTask, "Toggle")],
        ContextTarget::ContentFold { folded, .. } => vec![item(A::ToggleFold, if *folded { "Unfold" } else { "Fold" })],
        ContextTarget::ContentProse { .. } => vec![item(A::EditHere, "Edit note here"), item(A::CopyLine, "Copy line")],
        ContextTarget::ContentLine { .. } => vec![item(A::CopyLine, "Copy line")],
        ContextTarget::SheetCells { .. } => vec![item(A::CopyCells, "Copy")],
        ContextTarget::ContentSelected(inner) => {
            let mut items = vec![item(A::CopySelection, "Copy")];
            items.extend(context_items(inner));
            items
        }
        ContextTarget::Editor { has_selection, can_paste, link } => {
            let mut items = Vec::new();
            if link.is_some() {
                items.push(item(A::OpenLink, "Open link"));
            }
            if *has_selection {
                items.extend([item(A::EditorCut, "Cut"), item(A::EditorCopy, "Copy")]);
            }
            if *can_paste {
                items.push(item(A::EditorPaste, "Paste"));
            }
            items.push(item(A::EditorSelectAll, "Select all"));
            items
        }
        ContextTarget::OutlineItem { fold, .. } => {
            let mut items = vec![item(A::GoToHeading, "Go to heading")];
            if let Some(folded) = fold {
                items.push(item(A::ToggleFold, if *folded { "Unfold" } else { "Fold" }));
            }
            items
        }
        ContextTarget::Annotatable { inner, can_highlight, annotation } => {
            let mut items = annotation_items(*can_highlight, *annotation);
            items.extend(context_items(inner));
            items
        }
        ContextTarget::Tab { pinned, can_close, can_close_others, can_close_right, .. } => {
            let mut items = Vec::new();
            if *can_close {
                items.push(item(A::TabClose, "Close"));
            }
            if *can_close_others {
                items.push(item(A::TabCloseOthers, "Close Others"));
            }
            if *can_close_right {
                items.push(item(A::TabCloseRight, "Close to the Right"));
            }
            items.extend([item(A::TabTogglePin, if *pinned { "Unpin" } else { "Pin" }), item(A::TabCopyPath, "Copy Path"), item(A::TabReveal, "Reveal in File Tree")]);
            items
        }
        ContextTarget::HighlightColors { .. } => HighlightColor::ALL.into_iter().map(|color| ContextItem { action: A::PickColor(color), label: color.name(), swatch: Some(color) }).collect(),
    }
}

/// The open context menu.
#[derive(Debug, Clone)]
pub struct ContextMenu {
    /// Where the menu was requested (the pointer, or the focused row for the menu key).
    pub anchor: (u16, u16),
    pub target: ContextTarget,
    pub items: Vec<ContextItem>,
    pub selected: usize,
    /// The popup's rect, border included, clamped to the screen.
    pub area: Rect,
    /// Each item's row.
    pub item_rects: Vec<Rect>,
}

/// Outer size (border included) of a menu showing `items`.
pub fn menu_size(items: &[ContextItem]) -> (u16, u16) {
    crate::ui::dropdown::dropdown_size(&crate::ui::context_menu_rows(items))
}

/// Place a `size` popup requested at `anchor` so it stays inside `screen`: it opens down-right of the anchor and is
/// pushed back along an axis only as far as needed.
pub fn place_menu(anchor: (u16, u16), size: (u16, u16), screen: Rect) -> Rect {
    if screen.width == 0 || screen.height == 0 {
        return Rect::new(anchor.0, anchor.1, size.0, size.1);
    }
    let width = size.0.min(screen.width);
    let height = size.1.min(screen.height);
    let x = anchor.0.min(screen.right().saturating_sub(width)).max(screen.x);
    let y = anchor.1.min(screen.bottom().saturating_sub(height)).max(screen.y);
    Rect::new(x, y, width, height)
}

impl ContextMenu {
    /// Recompute `area` and `item_rects` for `screen`.
    pub fn layout(&mut self, screen: Rect) {
        self.area = place_menu(self.anchor, menu_size(&self.items), screen);
        let inner_width = self.area.width.saturating_sub(2);
        self.item_rects = (0..self.items.len().min(self.area.height.saturating_sub(2) as usize)).map(|row| Rect::new(self.area.x + 1, self.area.y + 1 + row as u16, inner_width, 1)).collect();
    }

    pub fn item_at(&self, column: u16, row: u16) -> Option<usize> {
        let pointer = ratatui::layout::Position::new(column, row);
        self.item_rects.iter().position(|rect| rect.contains(pointer))
    }

    pub fn selected_action(&self) -> Option<ContextAction> {
        self.items.get(self.selected).map(|item| item.action)
    }

    pub fn move_selection(&mut self, delta: isize) {
        let len = self.items.len() as isize;
        if len > 0 {
            self.selected = (self.selected as isize + delta).rem_euclid(len) as usize;
        }
    }
}

/// What the Properties dialog shows.
#[derive(Debug, Clone, Default)]
pub struct Properties {
    pub title: String,
    /// `(label, value)` rows, top to bottom. Facts the file system cannot give are left out.
    pub rows: Vec<(&'static str, String)>,
    /// The OK button, set by the renderer.
    pub close_rect: Rect,
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

fn format_time(time: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(time).format("%Y-%m-%d %H:%M").to_string()
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// Words of a note's text, frontmatter excluded.
fn word_count(text: &str) -> usize {
    let body = text.strip_prefix("---\n").and_then(|rest| rest.find("\n---").map(|end| &rest[end + 4..])).unwrap_or(text);
    body.split_whitespace().count()
}

/// `(notes, folders)` below `dir`, hidden entries and symlinks not followed.
fn count_items(dir: &Path) -> (usize, usize) {
    let (mut notes, mut folders) = (0, 0);
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, 0);
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            folders += 1;
            let (inner_notes, inner_folders) = count_items(&entry.path());
            notes += inner_notes;
            folders += inner_folders;
        } else if crate::vault::VaultFileKind::from_path(&entry.path()).is_some() {
            notes += 1;
        }
    }
    (notes, folders)
}

/// The facts the Properties dialog shows for `path`: name, path, kind, size, created/modified, words (Markdown
/// notes) or contained items (folders).
pub fn properties_for_path(path: &Path) -> Properties {
    let metadata = fs::metadata(path).ok();
    let is_folder = metadata.as_ref().is_some_and(|metadata| metadata.is_dir());
    let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| path.to_string_lossy().to_string());
    let kind = if is_folder { "Folder".to_string() } else { crate::vault::VaultFileKind::from_path(path).map_or("File".to_string(), |kind| kind.display_name().to_string()) };
    let mut rows = vec![("Name", name.clone()), ("Path", path.to_string_lossy().to_string()), ("Kind", kind)];
    if let Some(metadata) = metadata.as_ref() {
        if !is_folder {
            rows.push(("Size", human_size(metadata.len())));
        }
        if let Ok(created) = metadata.created() {
            rows.push(("Created", format_time(created)));
        }
        if let Ok(modified) = metadata.modified() {
            rows.push(("Modified", format_time(modified)));
        }
    }
    if is_folder {
        let (notes, folders) = count_items(path);
        rows.push(("Contains", format!("{}, {}", plural(notes, "note", "notes"), plural(folders, "folder", "folders"))));
    } else if crate::vault::VaultFileKind::from_path(path) == Some(crate::vault::VaultFileKind::Markdown) {
        if let Ok(text) = fs::read_to_string(path) {
            rows.push(("Words", word_count(&text).to_string()));
        }
    }
    Properties { title: name, rows, close_rect: Rect::default() }
}

/// The external URL (`http(s)://`) under character column `col` of `line`: a Markdown link or a bare URL.
pub fn url_at_column(line: &str, col: usize) -> Option<String> {
    let at = line.char_indices().nth(col).map_or(line.len(), |(byte, _)| byte);
    let is_web = |url: &str| url.starts_with("http://") || url.starts_with("https://");
    for (start, _) in line.char_indices().filter(|(_, ch)| *ch == '[') {
        if let Some(link) = crate::core::markdown::markdown_link_at(line, start) {
            if link.kind == crate::core::markdown::MarkdownLinkKind::Link && link.range.contains(&at) && is_web(link.destination) {
                return Some(link.destination.to_string());
            }
        }
    }
    for (start, _) in line.char_indices().filter(|(byte, _)| line[*byte..].starts_with("http")) {
        if let Some(len) = crate::core::markdown::bare_url_len(line, start) {
            if (start..start + len).contains(&at) {
                return Some(line[start..start + len].to_string());
            }
        }
    }
    None
}

impl App {
    /// Open `target`'s menu at `anchor`. Returns false (and opens nothing) when no item applies.
    pub fn open_context_menu(&mut self, anchor: (u16, u16), target: ContextTarget) -> bool {
        let items = context_items(&target);
        if items.is_empty() {
            return false;
        }
        let mut menu = ContextMenu { anchor, target, items, selected: 0, area: Rect::default(), item_rects: Vec::new() };
        menu.layout(self.state.screen_area);
        self.state.context_menu = Some(menu);
        true
    }

    pub fn close_context_menu(&mut self) {
        self.state.context_menu = None;
    }

    /// The vault root and every folder are valid paste destinations unless the cut item already lives there or
    /// would end up inside itself.
    pub fn can_paste_into(&self, destination: &Path) -> bool {
        match &self.vault.cut_buffer {
            Some(CutItem::Note { source_path, .. }) => source_path.parent() != Some(destination),
            Some(CutItem::Folder { source_path, .. }) => source_path.parent() != Some(destination) && !destination.starts_with(source_path),
            None => false,
        }
    }

    /// The menu target for sidebar row `index`.
    pub fn sidebar_context_target(&self, index: usize) -> Option<ContextTarget> {
        let item = self.vault.sidebar_items.get(index)?;
        Some(match &item.kind {
            SidebarItemKind::Note { note_id } => ContextTarget::SidebarNote { index, kind: self.vault.notes.iter().find(|note| note.id == *note_id)?.kind },
            SidebarItemKind::Folder(folder) => ContextTarget::SidebarFolder { index, is_root: folder.path == self.state.config.notes_path(), can_paste: self.can_paste_into(&folder.path), can_design: self.state.config.general.developer_mode },
        })
    }

    /// Whether the editor has something selected (any editing mode).
    pub fn editor_has_selection(&self) -> bool {
        self.editor.has_selection() || (self.state.config.editor.mode == EditingMode::Helix && self.editor.helix_primary().is_some_and(|selection| selection.anchor != selection.head))
    }

    /// The menu target under the pointer at `(column, row)`, from the last frame's regions.
    pub fn context_target_at(&self, column: u16, row: u16) -> Option<ContextTarget> {
        match self.state.regions.hit(column, row)? {
            Target::SidebarItem(index) => self.sidebar_context_target(*index),
            Target::Tab(index) | Target::TabClose(index) => self.tab_context_target(*index),
            Target::SidebarBlank if self.editor.mode == Mode::Normal => Some(ContextTarget::SidebarBlank { can_paste: self.can_paste_into(&self.state.config.notes_path()), can_design: self.state.config.general.developer_mode }),
            Target::OutlineItem(index) => self.outline_context_target(*index),
            Target::SheetCell => self.structured.sheet.cell_at(column, row, false).map(|(row, column)| ContextTarget::SheetCells { row, column }),
            Target::ContentItem(_) | Target::InlineImage { .. } | Target::CommentMarker { editor: false } => {
                let target = match crate::ui::regions::content_hit_at(self, column, row) {
                    Some(hit) => self.content_context_target(hit),
                    None => self.prose_target(crate::ui::regions::content_item_at(self, row)?.0),
                };
                let over_selection = self.pointer_over_content_selection(row);
                let annotation = self.content_pos_at(column, row).and_then(|(line, col)| self.annotation_at_source(line, col));
                let target = self.annotatable(target, over_selection, annotation);
                Some(if over_selection { ContextTarget::ContentSelected(Box::new(target)) } else { target })
            }
            Target::Editor | Target::CommentMarker { editor: true } => {
                let position = self.screen_to_editor_coords(column, row);
                let link = position.and_then(|(line, col)| self.editor.line(line).and_then(|text| url_at_column(text, col)));
                let annotation = position.and_then(|(line, col)| self.annotation_at_source(line, col));
                let target = ContextTarget::Editor { has_selection: self.editor_has_selection(), can_paste: self.clipboard().get_text().ok().flatten().is_some_and(|text| !text.is_empty()), link };
                Some(self.annotatable(target, self.editor_has_selection(), annotation))
            }
            _ => None,
        }
    }

    /// `target` wrapped with the highlight items that apply: highlighting the selection (when `selection` says the
    /// menu is about it and it holds prose) and the actions on `annotation`. Unchanged when none apply.
    fn annotatable(&self, target: ContextTarget, selection: bool, annotation: Option<AnnotationRef>) -> ContextTarget {
        if !self.annotations_available() {
            return target;
        }
        let can_highlight = selection && self.can_highlight_selection();
        let annotation = annotation.map(|annotation| AnnotationFacts { annotation, has_comment: self.annotation_comment(annotation).is_some() });
        if !can_highlight && annotation.is_none() {
            return target;
        }
        ContextTarget::Annotatable { inner: Box::new(target), can_highlight, annotation }
    }

    /// Whether the note item at screen row `row` shows any of the selected text.
    fn pointer_over_content_selection(&self, row: u16) -> bool {
        let Some(((first, _), (last, _))) = self.content_selection_range() else { return false };
        let Some((item, _, _)) = crate::ui::regions::content_item_at(self, row) else { return false };
        let line = self.document.content_items.get(item).map_or(usize::MAX, ContentItem::source_line);
        (first..=last).contains(&line)
    }

    pub fn outline_context_target(&self, index: usize) -> Option<ContextTarget> {
        let item = self.document.outline.get(index)?;
        let foldable = self.is_heading_at(item.line);
        Some(ContextTarget::OutlineItem { index, fold: foldable.then(|| self.is_heading_folded(item.line)) })
    }

    pub fn content_context_target(&self, hit: ContentHit) -> ContextTarget {
        match hit {
            ContentHit::Task { item } if self.is_read_only() => ContextTarget::ContentLine { item },
            ContentHit::Task { item } => ContextTarget::ContentTask { item },
            ContentHit::Link { item, url } => ContextTarget::ContentLink { item, url },
            ContentHit::Wiki { item, link } => ContextTarget::ContentWiki { item, target: link.target, heading: link.heading, is_valid: link.is_valid },
            ContentHit::InlineImage { item, selection } => {
                let path = self.item_inline_image_selections_at(item).into_iter().find(|(_, index)| *index == selection).map(|(path, _)| path).unwrap_or_default();
                ContextTarget::ContentImage { item, path }
            }
            ContentHit::Image { item, path } => ContextTarget::ContentImage { item, path },
            ContentHit::Diagram { item } => ContextTarget::ContentDiagram { item },
            ContentHit::Fold { item } => {
                let folded = if self.item_is_details_at(item) {
                    !self.is_details_open_at(item)
                } else if self.is_callout_foldable_at(item) {
                    self.is_callout_folded(item)
                } else {
                    self.is_heading_folded(item)
                };
                ContextTarget::ContentFold { item, folded }
            }
            ContentHit::Prose { item } => self.prose_target(item),
        }
    }

    /// The menu target for a plain line: editable in a note, copy-only in a read-only document.
    fn prose_target(&self, item: usize) -> ContextTarget {
        if self.is_read_only() {
            ContextTarget::ContentLine { item }
        } else {
            ContextTarget::ContentProse { item }
        }
    }

    /// The target and anchor for the menu key: the focused pane's current row (the pointer is not involved).
    pub fn context_target_for_focus(&self) -> Option<(ContextTarget, (u16, u16))> {
        if self.editor.mode == Mode::Edit {
            let area = self.editor.editor_area;
            let target = ContextTarget::Editor { has_selection: self.editor_has_selection(), can_paste: self.clipboard().get_text().ok().flatten().is_some_and(|text| !text.is_empty()), link: None };
            let (row, col) = self.editor.cursor();
            let target = self.annotatable(target, self.editor_has_selection(), self.annotation_at_source(row, col));
            return Some((target, (area.x.saturating_add(4), area.y.saturating_add(2))));
        }
        match self.state.focus {
            Focus::Sidebar => {
                let index = self.vault.selected_sidebar_index;
                let target = if index >= self.vault.sidebar_items.len() { ContextTarget::SidebarBlank { can_paste: self.can_paste_into(&self.state.config.notes_path()), can_design: self.state.config.general.developer_mode } } else { self.sidebar_context_target(index)? };
                let area = self.state.sidebar_area;
                let top = crate::ui::sidebar::sidebar_list_top(area);
                let last_row = area.height.saturating_sub(self.state.config.style.vertical_inset() + 1 + crate::ui::sidebar::SIDEBAR_HEADER_ROWS) as usize;
                let row = index.saturating_sub(self.vault.sidebar_scroll).min(last_row) as u16;
                Some((target, (area.x.saturating_add(3), top + row)))
            }
            Focus::Outline => {
                let index = self.document.outline_state.selected()?;
                let area = self.state.outline_area;
                let row = index.saturating_sub(self.document.outline_state.offset()).min(area.height.saturating_sub(2) as usize) as u16;
                Some((self.outline_context_target(index)?, (area.x.saturating_add(3), area.y + 1 + row)))
            }
            Focus::Content => {
                if !matches!(self.active_document_kind(), Some(crate::vault::VaultFileKind::Markdown | crate::vault::VaultFileKind::Word) | None) {
                    return None;
                }
                let item = self.document.content_cursor;
                let rect = self.state.content_item_rects.iter().find(|(index, _)| *index == item).map(|(_, rect)| *rect)?;
                let hit = crate::ui::regions::content_hit_for_item(self, item, true);
                let target = self.content_context_target(hit);
                let selected = self.content_has_selection();
                let target = self.annotatable(target, selected, self.annotation_on_content_cursor());
                let target = if selected { ContextTarget::ContentSelected(Box::new(target)) } else { target };
                Some((target, (rect.x.saturating_add(4), rect.y)))
            }
        }
    }

    /// Make sidebar row `index` the selected one, loading its note like keyboard navigation does, so row commands
    /// (rename, delete, cut, ...) act on it.
    pub fn select_sidebar_row(&mut self, index: usize) {
        if index >= self.vault.sidebar_items.len() {
            return;
        }
        self.vault.selected_sidebar_index = index;
        self.state.focus = Focus::Sidebar;
        self.sync_selected_note_from_sidebar();
        self.update_content_items();
        self.update_outline();
    }

    /// File-system path and folder-ness of sidebar row `index`.
    pub fn sidebar_row_path(&self, index: usize) -> Option<(PathBuf, bool)> {
        match &self.vault.sidebar_items.get(index)?.kind {
            SidebarItemKind::Folder(folder) => Some((folder.path.clone(), true)),
            SidebarItemKind::Note { note_id } => self.vault.notes.iter().find(|note| note.id == *note_id).and_then(|note| note.file_path.clone()).map(|path| (path, false)),
        }
    }

    pub fn copy_text_to_clipboard(&mut self, text: &str, what: &str) {
        match self.clipboard().set_text(text) {
            Ok(()) => self.show_toast(format!("Copied {what}"), ToastKind::Success),
            Err(error) => self.show_error_toast(format!("Couldn't copy {what}: {error}")),
        }
    }

    /// Show the file or folder in the system file manager.
    pub fn reveal_in_file_manager(&self, path: &Path) {
        #[cfg(target_os = "macos")]
        let _ = Command::new("open").arg("-R").arg(path).spawn();
        #[cfg(any(target_os = "android", target_os = "freebsd", target_os = "linux"))]
        let _ = Command::new("xdg-open").arg(if path.is_dir() { path } else { path.parent().unwrap_or(path) }).spawn();
        #[cfg(target_os = "windows")]
        let _ = Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
    }

    /// Open the Properties dialog for `path`.
    pub fn open_properties(&mut self, path: &Path) {
        self.state.properties = Some(properties_for_path(path));
        self.state.dialog = DialogState::Properties;
    }

    pub fn close_properties(&mut self) {
        self.state.properties = None;
        if self.state.dialog == DialogState::Properties {
            self.state.dialog = DialogState::None;
        }
    }

    /// Copy the selected note next to itself as "<name> copy" ("<name> copy 2", ...) and select the copy.
    pub fn duplicate_selected_note(&mut self) -> Result<PathBuf, String> {
        let (source, is_folder) = self.sidebar_row_path(self.vault.selected_sidebar_index).ok_or("Nothing selected")?;
        if is_folder {
            return Err("Folders cannot be duplicated".to_string());
        }
        self.ensure_existing_path_in_vault(&source, false)?;
        let parent = source.parent().ok_or("The note has no folder")?.to_path_buf();
        let stem = source.file_stem().map(|stem| stem.to_string_lossy().to_string()).ok_or("The note has no name")?;
        let extension = source.extension().map(|extension| extension.to_string_lossy().to_string());
        let mut destination = None;
        for copy in 1.. {
            let name = if copy == 1 { format!("{stem} copy") } else { format!("{stem} copy {copy}") };
            let candidate = self.confined_child_path(&parent, &name, extension.as_deref())?;
            if !candidate.exists() {
                destination = Some(candidate);
                break;
            }
        }
        let destination = destination.ok_or("No free name for the copy")?;
        fs::copy(&source, &destination).map_err(|error| format!("Could not duplicate: {error}"))?;
        self.load_notes_from_dir();
        if let Some(index) = (0..self.vault.sidebar_items.len()).find(|index| self.sidebar_row_path(*index).is_some_and(|(path, _)| path == destination)) {
            self.select_sidebar_row(index);
        }
        self.state.status_message = Some(format!("Duplicated: {}", destination.file_stem().map(|stem| stem.to_string_lossy()).unwrap_or_default()));
        Ok(destination)
    }

    /// Open the create dialog for a new note or folder inside `folder` (`None`: the vault root).
    pub fn open_create_dialog_in(&mut self, action: SidebarAction, folder: Option<PathBuf>) {
        if self.state.zen_mode {
            return;
        }
        self.state.input_buffer.clear();
        self.state.dialog_error = None;
        self.vault.target_folder = folder.filter(|folder| *folder != self.state.config.notes_path());
        self.state.dialog = match action {
            SidebarAction::NewFolder => DialogState::CreateFolder,
            SidebarAction::NewFile => DialogState::CreateDocument(crate::vault::VaultFileKind::Markdown),
            SidebarAction::NewDesign if self.state.config.general.developer_mode => DialogState::CreateDocument(crate::vault::VaultFileKind::Design),
            SidebarAction::NewDesign => return,
        };
    }

    /// The text of content item `index`, for "Copy line".
    pub fn content_item_text(&self, index: usize) -> Option<String> {
        let source_line = self.document.content_items.get(index)?.source_line();
        self.document().and_then(|document| document.line(source_line)).map(|line| line.trim_end().to_string())
    }

    /// The Mermaid (or other diagram) source of content item `index`.
    pub fn diagram_source_at(&self, index: usize) -> Option<String> {
        match self.document.content_items.get(index)? {
            ContentItem::Diagram { range, .. } => Some(self.document_slice(*range).to_string()),
            _ => None,
        }
    }

    /// Whether a `<details>` item is expanded.
    pub fn is_details_open_at(&self, index: usize) -> bool {
        match self.document.content_items.get(index) {
            Some(ContentItem::Details { source_line, .. }) => self.document.details_open_states.get(&(*source_line as usize)).copied().unwrap_or(false),
            _ => false,
        }
    }

    /// The text a "Copy path" of an image should copy: a URL as is, a local file as its resolved path.
    pub fn image_path_for_copy(&self, path: &str) -> String {
        let normalized = normalize_image_destination(path);
        if normalized.starts_with("http://") || normalized.starts_with("https://") {
            normalized
        } else {
            self.resolve_image_path(path).map(|resolved| resolved.to_string_lossy().to_string()).unwrap_or(normalized)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::VaultFileKind as Kind;

    fn actions(target: &ContextTarget) -> Vec<ContextAction> {
        context_items(target).into_iter().map(|item| item.action).collect()
    }

    #[test]
    fn a_note_row_offers_the_file_actions() {
        use ContextAction as A;
        let note = ContextTarget::SidebarNote { index: 0, kind: Kind::Markdown };
        assert_eq!(actions(&note), [A::Open, A::OpenInEditor, A::Rename, A::Duplicate, A::Cut, A::CopyPath, A::Reveal, A::Properties, A::Delete]);
        let canvas = ContextTarget::SidebarNote { index: 0, kind: Kind::Canvas };
        assert!(!actions(&canvas).contains(&A::OpenInEditor), "only Markdown opens in the text editor");
    }

    #[test]
    fn a_folder_row_offers_creation_and_only_pastes_with_a_cut_item() {
        use ContextAction as A;
        let folder = |can_paste| ContextTarget::SidebarFolder { index: 1, is_root: false, can_paste, can_design: false };
        assert_eq!(actions(&folder(false)), [A::NewNote, A::NewFolder, A::Rename, A::Cut, A::CopyPath, A::Reveal, A::Properties, A::Delete]);
        assert_eq!(actions(&folder(true)), [A::NewNote, A::NewFolder, A::Rename, A::Cut, A::Paste, A::CopyPath, A::Reveal, A::Properties, A::Delete]);
        let root = ContextTarget::SidebarFolder { index: 0, is_root: true, can_paste: false, can_design: false };
        assert_eq!(actions(&root), [A::NewNote, A::NewFolder, A::CopyPath, A::Reveal, A::Properties], "the vault root cannot be renamed, moved or deleted");
    }

    #[test]
    fn empty_sidebar_space_offers_creation_and_paste_if_any() {
        use ContextAction as A;
        assert_eq!(actions(&ContextTarget::SidebarBlank { can_paste: false, can_design: false }), [A::NewNote, A::NewFolder]);
        assert_eq!(actions(&ContextTarget::SidebarBlank { can_paste: false, can_design: true }), [A::NewNote, A::NewFolder, A::NewDesign], "developer mode adds New design");
        assert_eq!(actions(&ContextTarget::SidebarFolder { index: 1, is_root: false, can_paste: false, can_design: true })[..3], [A::NewNote, A::NewFolder, A::NewDesign]);
        assert_eq!(actions(&ContextTarget::SidebarBlank { can_paste: true, can_design: false }), [A::NewNote, A::NewFolder, A::Paste]);
    }

    #[test]
    fn content_targets_offer_only_what_applies_to_them() {
        use ContextAction as A;
        assert_eq!(actions(&ContextTarget::ContentLink { item: 0, url: "https://x.test".into() }), [A::OpenLink, A::CopyLink]);
        let wiki = |is_valid| ContextTarget::ContentWiki { item: 0, target: "Alpha".into(), heading: None, is_valid };
        assert_eq!(actions(&wiki(true)), [A::OpenLink, A::CopyLink]);
        assert_eq!(actions(&wiki(false)), [A::CreateNote, A::CopyLink], "a dangling wiki link can be created, not opened");
        assert_eq!(actions(&ContextTarget::ContentImage { item: 0, path: "a.png".into() }), [A::OpenImage, A::CopyPath]);
        assert_eq!(actions(&ContextTarget::ContentDiagram { item: 0 }), [A::OpenDiagram, A::CopyDiagramSource]);
        assert_eq!(actions(&ContextTarget::ContentTask { item: 0 }), [A::ToggleTask]);
        assert_eq!(actions(&ContextTarget::ContentProse { item: 0 }), [A::EditHere, A::CopyLine]);
        let fold = |folded| context_items(&ContextTarget::ContentFold { item: 0, folded })[0].label;
        assert_eq!((fold(false), fold(true)), ("Fold", "Unfold"));
    }

    #[test]
    fn editor_menu_omits_cut_copy_without_selection_and_paste_without_clipboard_text() {
        use ContextAction as A;
        let editor = |has_selection, can_paste, link: Option<&str>| ContextTarget::Editor { has_selection, can_paste, link: link.map(str::to_string) };
        assert_eq!(actions(&editor(false, false, None)), [A::EditorSelectAll]);
        assert_eq!(actions(&editor(true, false, None)), [A::EditorCut, A::EditorCopy, A::EditorSelectAll]);
        assert_eq!(actions(&editor(false, true, None)), [A::EditorPaste, A::EditorSelectAll]);
        assert_eq!(actions(&editor(true, true, Some("https://x.test"))), [A::OpenLink, A::EditorCut, A::EditorCopy, A::EditorPaste, A::EditorSelectAll]);
    }

    #[test]
    fn outline_menu_folds_only_headings_that_can_fold() {
        use ContextAction as A;
        assert_eq!(actions(&ContextTarget::OutlineItem { index: 0, fold: None }), [A::GoToHeading]);
        let folded = context_items(&ContextTarget::OutlineItem { index: 0, fold: Some(true) });
        assert_eq!(folded.iter().map(|item| item.action).collect::<Vec<_>>(), [A::GoToHeading, A::ToggleFold]);
        assert_eq!(folded[1].label, "Unfold");
    }

    #[test]
    fn highlight_items_appear_only_where_they_can_run() {
        use ContextAction as A;
        let prose = Box::new(ContextTarget::ContentProse { item: 0 });
        let facts = |has_comment| Some(AnnotationFacts { annotation: AnnotationRef { line: 0, start: 0 }, has_comment });
        let selected = ContextTarget::ContentSelected(Box::new(ContextTarget::Annotatable { inner: prose.clone(), can_highlight: true, annotation: None }));
        assert_eq!(actions(&selected), [A::CopySelection, A::Highlight, A::HighlightColor, A::HighlightAndComment, A::EditHere, A::CopyLine]);
        let commented = ContextTarget::Annotatable { inner: prose.clone(), can_highlight: false, annotation: facts(true) };
        assert_eq!(actions(&commented), [A::EditComment, A::ChangeColor, A::CopyComment, A::RemoveHighlight, A::EditHere, A::CopyLine]);
        assert_eq!(context_items(&commented)[0].label, "Edit comment…");
        let bare = ContextTarget::Annotatable { inner: prose, can_highlight: false, annotation: facts(false) };
        assert_eq!(actions(&bare), [A::EditComment, A::ChangeColor, A::RemoveHighlight, A::EditHere, A::CopyLine], "no Copy comment without one");
        assert_eq!(context_items(&bare)[0].label, "Add comment…");
        let colours = context_items(&ContextTarget::HighlightColors { annotation: None });
        assert_eq!(colours.iter().map(|item| item.swatch).collect::<Vec<_>>(), HighlightColor::ALL.map(Some));
    }

    #[test]
    fn menus_clamp_to_the_screen_edges() {
        let screen = Rect::new(0, 0, 80, 24);
        assert_eq!(place_menu((10, 5), (14, 6), screen), Rect::new(10, 5, 14, 6));
        assert_eq!(place_menu((75, 5), (14, 6), screen), Rect::new(66, 5, 14, 6), "pushed back from the right edge");
        assert_eq!(place_menu((10, 22), (14, 6), screen), Rect::new(10, 18, 14, 6), "pushed up from the bottom edge");
        assert_eq!(place_menu((79, 23), (14, 6), screen), Rect::new(66, 18, 14, 6));
        assert_eq!(place_menu((3, 3), (100, 40), screen), Rect::new(0, 0, 80, 24), "larger than the screen: fills it");
    }

    #[test]
    fn url_at_column_finds_markdown_and_bare_urls_only_under_the_pointer() {
        let line = "see [docs](https://a.test/x) and https://b.test now";
        assert_eq!(url_at_column(line, 6).as_deref(), Some("https://a.test/x"));
        assert_eq!(url_at_column(line, 35).as_deref(), Some("https://b.test"));
        assert_eq!(url_at_column(line, 1), None);
        assert_eq!(url_at_column("[wiki](note.md)", 2), None, "only web links open from the editor");
    }

    #[test]
    fn properties_describe_notes_and_folders() {
        let root = std::env::temp_dir().join(format!("ekphos-props-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("sub/deeper")).unwrap();
        fs::write(root.join("note.md"), "---\ntags: [a]\n---\n# Title\n\nthree short words\n").unwrap();
        fs::write(root.join("sub/other.md"), "x").unwrap();
        fs::write(root.join("sub/board.canvas"), "{}").unwrap();
        let note = properties_for_path(&root.join("note.md"));
        let value = |properties: &Properties, label: &str| properties.rows.iter().find(|(name, _)| *name == label).map(|(_, value)| value.clone());
        assert_eq!(value(&note, "Name").as_deref(), Some("note.md"));
        assert_eq!(value(&note, "Kind").as_deref(), Some("Note"));
        assert_eq!(value(&note, "Words").as_deref(), Some("5"), "frontmatter is not counted: # Title three short words");
        assert!(value(&note, "Size").is_some() && value(&note, "Modified").is_some());
        assert_eq!(value(&note, "Contains"), None);
        let folder = properties_for_path(&root);
        assert_eq!(value(&folder, "Kind").as_deref(), Some("Folder"));
        assert_eq!(value(&folder, "Contains").as_deref(), Some("3 notes, 2 folders"));
        assert_eq!(value(&folder, "Words"), None);
        let _ = fs::remove_dir_all(&root);
    }
}
