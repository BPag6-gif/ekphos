use super::*;
use crate::ui::regions::{content_hit_at, ContentHit, Target};

/// Remember the terminal row the pointer is on while it is over the editor being edited (the row the hover-line
/// tint follows), or forget it when the pointer is anywhere else (another pane, a dialog or menu above the editor).
fn track_editor_hover(app: &mut App, mouse: crossterm::event::MouseEvent) {
    let over_editor = app.editor.mode == Mode::Edit && matches!(app.state.regions.hit(mouse.column, mouse.row), Some(Target::Editor));
    app.editor.set_hover_row(over_editor.then_some(mouse.row));
}

/// Remember the terminal row of the pointer while it is over a file tree row (what the row hover follows), or forget
/// it once the pointer is anywhere else, including under a dialog or menu drawn above the tree. Only motion updates it.
fn track_sidebar_hover(app: &mut App, mouse: crossterm::event::MouseEvent) {
    if matches!(mouse.kind, MouseEventKind::Moved | MouseEventKind::Drag(_)) {
        let over_row = matches!(app.state.regions.hit(mouse.column, mouse.row), Some(Target::SidebarItem(_)));
        app.vault.sidebar_hover_row = over_row.then_some(mouse.row);
    }
}

pub(super) fn handle_mouse_event(app: &mut App, mouse: crossterm::event::MouseEvent) {
    handle_mouse_event_inner(app, mouse);
    app.tabs_reconcile();
    app.tabs_save();
}

fn handle_mouse_event_inner(app: &mut App, mouse: crossterm::event::MouseEvent) {
    app.state.keymap.reset_pending();
    // Hit-testing reads the regions registered for the last frame; refresh them from the current state first, so
    // events that arrive in one batch (before the next frame) see dialogs and menus opened or closed by the
    // events before them, and so a mouse event before the first frame still finds its targets.
    ui::regions::build(app, app.state.screen_area);
    track_editor_hover(app, mouse);
    track_sidebar_hover(app, mouse);
    if handle_menu_bar_mouse(app, mouse) {
        return;
    }
    if handle_tab_bar_mouse(app, mouse) {
        return;
    }
    if matches!(mouse.kind, MouseEventKind::Down(_)) {
        app.state.toolbar.keyboard_focus = None;
    }
    if app.state.dialog == DialogState::EditorModeSelector {
        return;
    }
    let mouse_x = mouse.column;
    let mouse_y = mouse.row;
    if app.state.context_menu.is_some() && handle_context_menu_mouse(app, mouse) {
        return;
    }
    if app.state.footer.settings_menu.is_some() && handle_footer_mouse(app, mouse) {
        return;
    }
    if !matches!(app.search.search_picker, SearchPickerState::Closed) {
        if app.is_inside_search_picker(mouse_x, mouse_y) {
            match mouse.kind {
                MouseEventKind::ScrollUp => {
                    app.search_picker_scroll_up();
                    return;
                }
                MouseEventKind::ScrollDown => {
                    app.search_picker_scroll_down();
                    return;
                }
                MouseEventKind::Down(MouseButton::Left) => {
                    match app.search_picker_click(mouse_x, mouse_y) {
                        2 => {
                            app.select_search_picker_result();
                        }
                        1 => {}
                        _ => {}
                    }
                    return;
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    return;
                }
                _ => {}
            }
        } else if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
            app.close_search_picker();
            return;
        }
        return;
    }
    if handle_footer_mouse(app, mouse) {
        return;
    }
    if app.state.dialog == DialogState::None && !app.state.show_welcome && app.state.show_changelog {
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let pointer = ratatui::layout::Position::new(mouse_x, mouse_y);
                if let Some(url) = app.state.changelog_links.iter().find(|(area, _)| area.contains(pointer)).map(|(_, url)| url.clone()) {
                    app.open_link(&url);
                }
            }
            MouseEventKind::ScrollDown => {
                app.state.changelog_scroll = app.state.changelog_scroll.saturating_add(1);
            }
            MouseEventKind::ScrollUp => {
                app.state.changelog_scroll = app.state.changelog_scroll.saturating_sub(1);
            }
            _ => {}
        }
        return;
    }
    if app.state.dialog == DialogState::Properties {
        if mouse.kind == MouseEventKind::Down(MouseButton::Left) && app.state.regions.hit(mouse_x, mouse_y) == Some(&Target::PropertiesClose) {
            app.close_properties();
        }
        return;
    }
    if app.state.dialog == DialogState::ThemeSelector {
        handle_theme_picker_mouse(app, mouse);
        return;
    }
    if app.state.dialog == DialogState::GraphView {
        handle_graph_view_mouse(app, mouse);
        return;
    }
    if app.state.dialog == DialogState::DiagramViewer {
        handle_diagram_viewer_mouse(app, mouse);
        return;
    }
    if app.state.dialog == DialogState::TaskView {
        handle_task_view_mouse(app, mouse);
        return;
    }
    if app.state.dialog == DialogState::AnnotationComment {
        return;
    }
    if handle_toolbar_mouse(app, mouse) {
        return;
    }
    if handle_design_mouse(app, mouse) {
        return;
    }
    if app.state.dialog == DialogState::None && handle_annotation_mouse(app, mouse) {
        return;
    }
    if app.editor.mode == Mode::Edit {
        handle_edit_mode_mouse(app, mouse);
        return;
    }
    if app.editor.mode == Mode::Normal && app.state.dialog == DialogState::None && !app.state.show_welcome && !app.state.show_changelog {
        let in_content_area = mouse_x >= app.state.content_area.x && mouse_x < app.state.content_area.x + app.state.content_area.width && mouse_y >= app.state.content_area.y && mouse_y < app.state.content_area.y + app.state.content_area.height;
        if !in_content_area && app.canvas_editor_active() && matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) && !app.canvas_commit_node_edit() {
            return;
        }
        if !in_content_area && app.active_document_kind() == Some(crate::vault::VaultFileKind::Canvas) && matches!(mouse.kind, MouseEventKind::Moved) {
            app.structured.canvas.hovered_node = None;
            app.structured.canvas.hovered_edge = None;
            app.structured.canvas.hovered_resize = None;
            app.structured.canvas.shortcut_toggle_hovered = false;
        }
        if (in_content_area || app.canvas_interaction_active() || app.canvas_overlay_active() || app.structured.sheet.drag_from.is_some()) && handle_structured_document_mouse(app, mouse) {
            return;
        }
        match mouse.kind {
            MouseEventKind::Moved => {
                if in_content_area {
                    let hovered_inline_image = app.state.inline_image_rects.iter().find(|image| mouse_x >= image.rect.x && mouse_x < image.rect.x + image.rect.width && mouse_y >= image.rect.y && mouse_y < image.rect.y + image.rect.height);
                    app.state.mouse_hover_inline_image = hovered_inline_image.map(|image| (image.item_index, image.selection_index));
                    let hovered_item = crate::ui::regions::content_item_at(app, mouse_y).map(|(idx, _, _)| idx);
                    if let Some(idx) = hovered_item {
                        if app.state.mouse_hover_inline_image.is_some() || app.item_has_link_at(idx) || app.item_is_image_at(idx).is_some() || app.item_is_diagram_at(idx) {
                            app.state.mouse_hover_item = Some(idx);
                        } else {
                            app.state.mouse_hover_item = None;
                        }
                    } else {
                        app.state.mouse_hover_item = None;
                    }
                } else {
                    app.state.mouse_hover_item = None;
                    app.state.mouse_hover_inline_image = None;
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                app.clear_content_selection();
                let in_sidebar_area = app.state.sidebar_area.width > 0 && mouse_x >= app.state.sidebar_area.x && mouse_x < app.state.sidebar_area.x + app.state.sidebar_area.width && mouse_y >= app.state.sidebar_area.y && mouse_y < app.state.sidebar_area.y + app.state.sidebar_area.height;
                let in_outline_area = app.state.outline_area.width > 0 && mouse_x >= app.state.outline_area.x && mouse_x < app.state.outline_area.x + app.state.outline_area.width && mouse_y >= app.state.outline_area.y && mouse_y < app.state.outline_area.y + app.state.outline_area.height;
                // Any click inside a pane moves the focus highlight to that pane.
                if in_sidebar_area {
                    app.state.focus = Focus::Sidebar;
                } else if in_outline_area {
                    app.state.focus = Focus::Outline;
                } else if in_content_area {
                    app.state.focus = Focus::Content;
                }
                match app.state.regions.hit(mouse_x, mouse_y).cloned() {
                    Some(Target::SidebarItem(index)) => {
                        app.vault.selected_sidebar_index = index;
                        app.state.focus = Focus::Sidebar;
                        open_sidebar_row(app, index, mouse.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER));
                    }
                    Some(Target::OutlineItem(index)) => {
                        app.document.outline_state.select(Some(index));
                        app.state.focus = Focus::Outline;
                        execute_app_command(app, AppCommand::Activate);
                    }
                    Some(Target::InlineImage { .. } | Target::ContentItem(_)) => {
                        if let Some(hit) = content_hit_at(app, mouse_x, mouse_y) {
                            if matches!(hit, ContentHit::InlineImage { .. } | ContentHit::Image { .. } | ContentHit::Diagram { .. }) {
                                // Pictures have no text to select: they react to the press itself.
                                focus_content_hit(app, &hit);
                                activate_content_hit(app, hit);
                            } else {
                                // The press may start a text selection: its click waits for the release.
                                focus_content_hit(app, &hit);
                                app.begin_content_drag(mouse_x, mouse_y, Some(hit));
                            }
                        }
                    }
                    _ => {}
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => app.drag_content(mouse_x, mouse_y),
            MouseEventKind::Up(MouseButton::Left) => {
                if let Some(hit) = app.finish_content_drag() {
                    activate_content_hit(app, hit);
                }
            }
            MouseEventKind::Down(MouseButton::Middle) => {
                // A middle-click on a file in the tree opens it in a tab of its own.
                if let Some(Target::SidebarItem(index)) = app.state.regions.hit(mouse_x, mouse_y).cloned() {
                    app.vault.selected_sidebar_index = index;
                    app.state.focus = Focus::Sidebar;
                    open_sidebar_row(app, index, true);
                }
            }
            MouseEventKind::Down(MouseButton::Right) => {
                open_context_menu_at_pointer(app, mouse_x, mouse_y);
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let down = matches!(mouse.kind, MouseEventKind::ScrollDown);
                if !wheel_scroll_side_panels(app, mouse_x, mouse_y, down) && in_content_area {
                    wheel_scroll_content(app, down);
                }
            }
            _ => {}
        }
    }
}

/// Open sidebar row `index` as a click does. A note opens in the current preview tab, or in a tab of its own with
/// `new_tab` (middle-click, Ctrl- or Cmd-click); a second click within a moment keeps the tab for good.
fn open_sidebar_row(app: &mut App, index: usize, new_tab: bool) {
    let is_note = matches!(app.vault.sidebar_items.get(index).map(|item| &item.kind), Some(SidebarItemKind::Note { .. }));
    let double = app.state.tabs.last_tree_click.is_some_and(|(at, previous)| previous == index && at.elapsed() < std::time::Duration::from_millis(400));
    app.state.tabs.last_tree_click = Some((std::time::Instant::now(), index));
    app.state.tabs.new_tab_requested = new_tab && is_note;
    execute_app_command(app, AppCommand::Activate);
    app.tabs_reconcile();
    app.state.tabs.new_tab_requested = false;
    if double && is_note {
        app.tab_make_permanent(app.state.tabs.active);
    }
}

/// Mouse on an open spreadsheet: press selects a cell (or switches to the sheet tab), a drag selects the
/// rectangle and its release copies it, the wheel scrolls (Shift+wheel and horizontal wheels sideways).
fn handle_sheet_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            app.state.focus = Focus::Content;
            if let Some((index, _)) = app.structured.sheet.view.tab_rects.iter().find(|(_, rect)| rect.contains(pointer)).copied() {
                app.sheet_select(index);
            } else {
                app.sheet_press(mouse.column, mouse.row);
            }
            true
        }
        MouseEventKind::Drag(MouseButton::Left) if app.structured.sheet.drag_from.is_some() => {
            app.sheet_drag(mouse.column, mouse.row);
            true
        }
        MouseEventKind::Up(MouseButton::Left) if app.structured.sheet.drag_from.is_some() => {
            app.sheet_release();
            true
        }
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
            app.sheet_wheel(matches!(mouse.kind, MouseEventKind::ScrollDown), mouse.modifiers.contains(KeyModifiers::SHIFT));
            true
        }
        MouseEventKind::ScrollRight | MouseEventKind::ScrollLeft => {
            app.sheet_wheel(matches!(mouse.kind, MouseEventKind::ScrollRight), true);
            true
        }
        _ => false,
    }
}

/// Mouse on an open PDF: a click focuses the page area, the wheel turns pages (through `row_viewport`).
fn handle_pdf_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            app.state.focus = Focus::Content;
            true
        }
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp | MouseEventKind::ScrollRight | MouseEventKind::ScrollLeft => {
            app.pdf_wheel(matches!(mouse.kind, MouseEventKind::ScrollDown | MouseEventKind::ScrollRight));
            true
        }
        _ => false,
    }
}

/// Mouse on an open table: a click focuses it; the wheel scrolls rows, Shift+wheel and horizontal wheels columns
/// (through `row_viewport`).
fn handle_csv_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            app.state.focus = Focus::Content;
            true
        }
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
            app.csv_wheel(matches!(mouse.kind, MouseEventKind::ScrollDown), mouse.modifiers.contains(KeyModifiers::SHIFT));
            true
        }
        MouseEventKind::ScrollRight | MouseEventKind::ScrollLeft => {
            app.csv_wheel(matches!(mouse.kind, MouseEventKind::ScrollRight), true);
            true
        }
        _ => false,
    }
}

fn handle_structured_document_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    match app.active_document_kind() {
        Some(crate::vault::VaultFileKind::Sheet) => handle_sheet_mouse(app, mouse),
        Some(crate::vault::VaultFileKind::Pdf) => handle_pdf_mouse(app, mouse),
        Some(crate::vault::VaultFileKind::Csv) => handle_csv_mouse(app, mouse),
        Some(crate::vault::VaultFileKind::Base) => match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
                if app.structured.base.column_left_rect.is_some_and(|rect| rect.contains(pointer)) {
                    app.base_move_column(-1);
                    app.state.focus = Focus::Content;
                } else if app.structured.base.column_right_rect.is_some_and(|rect| rect.contains(pointer)) {
                    app.base_move_column(1);
                    app.state.focus = Focus::Content;
                } else if let Some((row, _)) = app.structured.base.row_rects.iter().find(|(_, rect)| rect.contains(pointer)).copied() {
                    app.structured.base.selected_row = row;
                    app.state.focus = Focus::Content;
                }
                true
            }
            MouseEventKind::ScrollDown => {
                app.base_move_selection(1);
                true
            }
            MouseEventKind::ScrollUp => {
                app.base_move_selection(-1);
                true
            }
            _ => false,
        },
        Some(crate::vault::VaultFileKind::Canvas) => {
            if app.canvas_overlay_active() && handle_canvas_overlay_mouse(app, mouse) {
                return true;
            }
            match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
                    if app.structured.canvas.shortcut_toggle_rect.is_some_and(|rect| rect.contains(pointer)) {
                        app.canvas_toggle_shortcuts();
                        return true;
                    }
                    if matches!(app.structured.canvas.interaction, crate::app::CanvasInteraction::Connecting { .. }) {
                        if let Some((node, rect)) = app.structured.canvas.node_rects.iter().rev().find(|(_, rect)| rect.contains(pointer)).copied() {
                            app.canvas_end_pointer_interaction(Some((node, Some(canvas_side_at(rect, pointer)))));
                            return true;
                        }
                    }
                    if let Some((side, _)) = app.structured.canvas.handle_rects.iter().find(|(_, rect)| rect.contains(pointer)).copied() {
                        app.canvas_begin_connect(Some(side), Some((mouse.column, mouse.row)));
                        return true;
                    }
                    if let Some((handle, _)) = app.structured.canvas.resize_rects.iter().find(|(_, rect)| rect.contains(pointer)).copied() {
                        app.canvas_begin_node_resize(app.structured.canvas.selected_node, handle, (mouse.column, mouse.row));
                        return true;
                    }
                    if let Some(editor_node) = app.structured.canvas.editor.as_ref().map(|editor| editor.node) {
                        if app.canvas_editor_contains(pointer) {
                            app.canvas_edit_place_cursor(pointer);
                            return true;
                        }
                        let inside_node = app.structured.canvas.node_rects.iter().any(|(node, rect)| *node == editor_node && rect.contains(pointer));
                        if inside_node || !app.canvas_commit_node_edit() {
                            return true;
                        }
                    }
                    if let Some((node, _)) = app.structured.canvas.node_rects.iter().rev().find(|(_, rect)| rect.contains(pointer)).copied() {
                        app.structured.canvas.last_background_click = None;
                        let double_click = app.structured.canvas.last_click.is_some_and(|(when, previous)| previous == node && when.elapsed() < std::time::Duration::from_millis(400));
                        app.structured.canvas.last_click = Some((std::time::Instant::now(), node));
                        app.canvas_begin_node_drag(node, (mouse.column, mouse.row));
                        if double_click {
                            app.structured.canvas.last_click = None;
                            app.structured.canvas.interaction = crate::app::CanvasInteraction::Idle;
                            app.canvas_activate_selected_node();
                        }
                        return true;
                    }
                    if let Some((edge, _)) = app.structured.canvas.edge_cells.iter().rev().find(|(_, position)| *position == pointer).copied() {
                        app.structured.canvas.last_click = None;
                        app.structured.canvas.last_background_click = None;
                        app.canvas_select_edge(edge);
                        return true;
                    }
                    if app.structured.canvas.view_area.contains(pointer) {
                        app.structured.canvas.last_click = None;
                        let double_click = app.structured.canvas.last_background_click.is_some_and(|(when, previous)| when.elapsed() < std::time::Duration::from_millis(400) && previous.x.abs_diff(pointer.x) <= 1 && previous.y.abs_diff(pointer.y) <= 1);
                        app.structured.canvas.last_background_click = Some((std::time::Instant::now(), pointer));
                        if double_click {
                            app.structured.canvas.last_background_click = None;
                            app.canvas_open_context_menu(pointer, crate::app::CanvasMenuTarget::Background);
                            app.canvas_execute_menu_action(crate::app::CanvasMenuAction::AddText);
                            return true;
                        }
                        app.canvas_begin_pan((mouse.column, mouse.row));
                    }
                    true
                }
                MouseEventKind::Down(MouseButton::Middle) => {
                    app.structured.canvas.last_click = None;
                    app.structured.canvas.last_background_click = None;
                    let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
                    if app.structured.canvas.view_area.contains(pointer) {
                        app.canvas_begin_pan((mouse.column, mouse.row));
                    }
                    true
                }
                MouseEventKind::Down(MouseButton::Right) => {
                    app.structured.canvas.last_click = None;
                    app.structured.canvas.last_background_click = None;
                    let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
                    if !app.structured.canvas.view_area.contains(pointer) {
                        return true;
                    }
                    if app.canvas_editor_active() && !app.canvas_commit_node_edit() {
                        return true;
                    }
                    if let Some((node, _)) = app.structured.canvas.node_rects.iter().rev().find(|(_, rect)| rect.contains(pointer)).copied() {
                        app.canvas_open_context_menu(pointer, crate::app::CanvasMenuTarget::Node(node));
                    } else if let Some((edge, _)) = app.structured.canvas.edge_cells.iter().rev().find(|(_, position)| *position == pointer).copied() {
                        app.canvas_open_context_menu(pointer, crate::app::CanvasMenuTarget::Edge(edge));
                    } else {
                        app.canvas_open_context_menu(pointer, crate::app::CanvasMenuTarget::Background);
                    }
                    true
                }
                MouseEventKind::Drag(MouseButton::Left) => {
                    let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
                    app.structured.canvas.hovered_node = app.structured.canvas.node_rects.iter().rev().find(|(_, rect)| rect.contains(pointer)).map(|(node, _)| *node);
                    app.canvas_pointer_drag_with_aspect((mouse.column, mouse.row), mouse.modifiers.contains(KeyModifiers::SHIFT));
                    true
                }
                MouseEventKind::Drag(MouseButton::Middle) => {
                    app.canvas_pointer_drag((mouse.column, mouse.row));
                    true
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
                    let target = app.structured.canvas.node_rects.iter().rev().find(|(_, rect)| rect.contains(pointer)).map(|(node, rect)| (*node, Some(canvas_side_at(*rect, pointer))));
                    app.canvas_end_pointer_interaction(target);
                    true
                }
                MouseEventKind::Up(MouseButton::Middle) => {
                    app.canvas_end_pointer_interaction(None);
                    true
                }
                MouseEventKind::Moved => {
                    let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
                    app.structured.canvas.shortcut_toggle_hovered = app.structured.canvas.shortcut_toggle_rect.is_some_and(|rect| rect.contains(pointer));
                    app.structured.canvas.hovered_node = app.structured.canvas.node_rects.iter().rev().find(|(_, rect)| rect.contains(pointer)).map(|(node, _)| *node);
                    app.structured.canvas.hovered_edge = if app.structured.canvas.hovered_node.is_none() { app.structured.canvas.edge_cells.iter().rev().find(|(_, position)| *position == pointer).map(|(edge, _)| *edge) } else { None };
                    app.structured.canvas.hovered_resize = app.structured.canvas.resize_rects.iter().find(|(_, rect)| rect.contains(pointer)).map(|(handle, _)| (*handle, pointer));
                    true
                }
                MouseEventKind::ScrollUp => {
                    let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
                    if app.canvas_editor_contains(pointer) {
                        app.canvas_edit_scroll(-3);
                    } else {
                        app.canvas_zoom_at(1.1, Some((mouse.column, mouse.row)));
                    }
                    true
                }
                MouseEventKind::ScrollDown => {
                    let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
                    if app.canvas_editor_contains(pointer) {
                        app.canvas_edit_scroll(3);
                    } else {
                        app.canvas_zoom_at(1.0 / 1.1, Some((mouse.column, mouse.row)));
                    }
                    true
                }
                _ => false,
            }
        }
        Some(crate::vault::VaultFileKind::Markdown | crate::vault::VaultFileKind::Design | crate::vault::VaultFileKind::Word) | None => false,
    }
}

fn handle_canvas_overlay_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) -> bool {
    let pointer = ratatui::layout::Position::new(mouse.column, mouse.row);
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Right | MouseButton::Middle) => {
            app.canvas_close_overlay();
            false
        }
        MouseEventKind::Down(MouseButton::Left) => match &app.structured.canvas.overlay {
            crate::app::CanvasOverlay::Menu(menu) => {
                let action = menu.item_rects.iter().find(|(_, rect)| rect.contains(pointer)).map(|(action, _)| *action);
                if let Some(action) = action {
                    app.canvas_execute_menu_action(action);
                } else {
                    app.canvas_close_overlay();
                }
                true
            }
            crate::app::CanvasOverlay::FilePicker(picker) => {
                let clicked = picker.result_rects.iter().find(|(_, rect)| rect.contains(pointer)).map(|(index, _)| *index);
                if let Some(index) = clicked {
                    let now = std::time::Instant::now();
                    let double_click = picker.last_click.is_some_and(|(when, previous)| previous == index && now.duration_since(when) < std::time::Duration::from_millis(400));
                    if let crate::app::CanvasOverlay::FilePicker(picker) = &mut app.structured.canvas.overlay {
                        picker.selected_index = index;
                        picker.last_click = Some((now, index));
                    }
                    if double_click {
                        app.canvas_activate_file_picker_selection();
                    }
                } else if !picker.area.contains(pointer) {
                    app.canvas_close_overlay();
                }
                true
            }
            crate::app::CanvasOverlay::None => false,
        },
        MouseEventKind::Moved => {
            match &app.structured.canvas.overlay {
                crate::app::CanvasOverlay::Menu(menu) => {
                    let hovered = menu.item_rects.iter().position(|(_, rect)| rect.contains(pointer));
                    if let (Some(index), crate::app::CanvasOverlay::Menu(menu)) = (hovered, &mut app.structured.canvas.overlay) {
                        menu.selected_index = index;
                    }
                }
                crate::app::CanvasOverlay::FilePicker(picker) => {
                    let hovered = picker.result_rects.iter().find(|(_, rect)| rect.contains(pointer)).map(|(index, _)| *index);
                    if let (Some(index), crate::app::CanvasOverlay::FilePicker(picker)) = (hovered, &mut app.structured.canvas.overlay) {
                        picker.selected_index = index;
                    }
                }
                crate::app::CanvasOverlay::None => return false,
            }
            true
        }
        MouseEventKind::ScrollUp => {
            if matches!(app.structured.canvas.overlay, crate::app::CanvasOverlay::Menu(_)) {
                app.canvas_menu_move_selection(-1);
            } else {
                app.canvas_file_picker_move_selection(-1);
            }
            true
        }
        MouseEventKind::ScrollDown => {
            if matches!(app.structured.canvas.overlay, crate::app::CanvasOverlay::Menu(_)) {
                app.canvas_menu_move_selection(1);
            } else {
                app.canvas_file_picker_move_selection(1);
            }
            true
        }
        _ => true,
    }
}

fn canvas_side_at(rect: ratatui::layout::Rect, pointer: ratatui::layout::Position) -> crate::canvas::CanvasSide {
    let distances = [
        (pointer.y.saturating_sub(rect.y), crate::canvas::CanvasSide::Top),
        (rect.right().saturating_sub(1).saturating_sub(pointer.x), crate::canvas::CanvasSide::Right),
        (rect.bottom().saturating_sub(1).saturating_sub(pointer.y), crate::canvas::CanvasSide::Bottom),
        (pointer.x.saturating_sub(rect.x), crate::canvas::CanvasSide::Left),
    ];
    distances.into_iter().min_by_key(|(distance, _)| *distance).map(|(_, side)| side).unwrap_or(crate::canvas::CanvasSide::Right)
}

pub(super) fn handle_paste_event(app: &mut App, text: String) {
    app.state.keymap.reset_pending();
    if paste_into_comment_dialog(app, &text) {
        return;
    }
    if app.canvas_editor_active() {
        app.canvas_edit_insert(&text);
        return;
    }
    if app.editor.mode != Mode::Edit {
        return;
    }
    if app.state.config.editor.mode == EditingMode::Helix {
        app.editor.helix.pending = None;
        if app.editor.helix.mode.is_prompt() {
            app.editor.helix.prompt.push_str(text.lines().next().unwrap_or_default());
            app.update_editor_block();
            return;
        }
    }
    paste_into_editor(app, Some(text));
}

pub(super) fn paste_into_editor(app: &mut App, fallback: Option<String>) {
    app.state.context_menu = None;
    app.editor.wiki_autocomplete = WikiAutocompleteState::None;
    if app.state.config.editor.mode == EditingMode::Vim && matches!(app.editor.vim.mode, VimMode::Normal | VimMode::Visual | VimMode::VisualLine | VimMode::VisualBlock) {
        app.editor.cancel_selection();
        app.editor.vim.mode = VimMode::Insert;
        update_cursor_style(app);
    }
    match app.clipboard_image_link() {
        Some(Ok(link)) => insert_pasted_text(app, link),
        Some(Err(error)) => app.show_error_toast(error),
        None => paste_clipboard_text(app, fallback),
    }
    app.update_editor_highlights();
    app.update_editor_block();
    if let Some(view_height) = app.editor.editor_view_height.checked_sub(2) {
        if view_height > 0 {
            app.update_editor_scroll(view_height);
        }
    }
}

fn paste_clipboard_text(app: &mut App, fallback: Option<String>) {
    let paste_text = match clipboard::get_content_as_markdown_from(app.clipboard()) {
        Ok(ClipboardContent::Markdown(md)) => Some(md),
        Ok(ClipboardContent::PlainText(txt)) => Some(txt),
        Ok(ClipboardContent::Empty) => fallback,
        Err(e) => {
            app.show_error_toast(format!("Clipboard: {}", e));
            fallback
        }
    };
    if let Some(paste_text) = paste_text.filter(|text| !text.is_empty()) {
        insert_pasted_text(app, paste_text);
    } else if app.state.config.editor.mode == EditingMode::Helix {
        if let Ok(Some(text)) = app.clipboard().get_text() {
            helix_insert_pasted_text(app, text);
        }
    } else {
        app.editor.paste();
    }
}

fn insert_pasted_text(app: &mut App, text: String) {
    if text.contains('\n') {
        app.state.needs_full_clear = true;
    }
    if app.state.config.editor.mode == EditingMode::Helix {
        helix_insert_pasted_text(app, text);
    } else {
        app.editor.insert_str(&text);
    }
}

/// Wheel over the sidebar or outline scrolls that list's viewport (not its selection), whatever has focus.
/// Returns false when the pointer is over neither.
fn wheel_scroll_side_panels(app: &mut App, column: u16, row: u16, down: bool) -> bool {
    let pointer = ratatui::layout::Position::new(column, row);
    let step = crate::ui::scroll::WHEEL_STEP;
    let shift = |value: usize| if down { value.saturating_add(step) } else { value.saturating_sub(step) };
    if app.state.sidebar_area.contains(pointer) {
        app.vault.sidebar_scroll = shift(app.vault.sidebar_scroll);
        true
    } else if app.state.outline_area.contains(pointer) {
        let offset = shift(app.document.outline_state.offset());
        *app.document.outline_state.offset_mut() = offset;
        true
    } else {
        false
    }
}

/// A left press on `hit`: focus the note and put the cursor on the item (a thumbnail also selects itself).
fn focus_content_hit(app: &mut App, hit: &ContentHit) {
    app.state.focus = Focus::Content;
    if let ContentHit::InlineImage { item, selection } = hit {
        app.document.content_cursor = *item;
        app.document.selected_link_index = *selection;
        return;
    }
    let item = hit.item();
    if app.is_content_item_visible(item) {
        app.document.content_cursor = item;
        app.document.selected_link_index = 0;
    }
}

/// Act on a left click on `hit`: the thing under the pointer inside the rendered note. For a press that could
/// still become a text selection this runs when the button is released.
fn activate_content_hit(app: &mut App, hit: ContentHit) {
    if matches!(hit, ContentHit::InlineImage { .. }) {
        open_selected_content_target(app);
        return;
    }
    match hit {
        ContentHit::Task { item } => app.toggle_task_at(item),
        ContentHit::Link { url, .. } => app.open_link(&url),
        ContentHit::Wiki { link, .. } => {
            if link.is_valid {
                app.navigate_to_wiki_link_with_heading(&link.target, link.heading.as_deref());
            } else {
                app.editor.pending_wiki_target = Some(link.target);
                app.state.dialog = DialogState::CreateWikiNote;
            }
        }
        ContentHit::Diagram { item } => {
            app.open_diagram_viewer(item);
        }
        ContentHit::Image { path, .. } => app.open_path_or_url(&path),
        ContentHit::Fold { item } => {
            if app.item_is_details_at(item) {
                app.toggle_details_at(item);
            } else if app.is_callout_foldable_at(item) {
                app.toggle_callout_fold_at(item);
            } else if app.is_heading_at(item) {
                app.toggle_heading_fold_at(item);
            }
        }
        ContentHit::InlineImage { .. } | ContentHit::Prose { .. } => {}
    }
}

/// The theme picker: a click highlights (and previews) a row, a click on the highlighted row applies it, the
/// wheel steps through the list.
fn handle_theme_picker_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) {
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            if let Some(Target::ThemeRow(index)) = app.state.regions.hit(mouse.column, mouse.row).cloned() {
                if app.state.theme_picker.as_ref().is_some_and(|picker| picker.selected == index) {
                    app.confirm_theme_selection();
                } else {
                    app.theme_selector_select(index);
                }
            }
        }
        MouseEventKind::ScrollUp => app.theme_selector_select_prev(),
        MouseEventKind::ScrollDown => app.theme_selector_select_next(),
        _ => {}
    }
}

/// Wheel over the rendered note moves its viewport by `WHEEL_STEP` screen rows. The move is only recorded here
/// (`crate::ui::row_viewport::WheelQueue`); the next frame knows the item heights, applies it, clamps it to the
/// last page and pulls the cursor inside.
fn wheel_scroll_content(app: &mut App, down: bool) {
    app.document.content_wheel.push(down);
    app.document.content_viewport_pinned = true;
}

pub(super) fn handle_edit_mode_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) {
    let mouse_x = mouse.column;
    let mouse_y = mouse.row;
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            app.state.context_menu = None;
            if let Some((row, col)) = app.screen_to_editor_coords(mouse_x, mouse_y) {
                let line_count = app.editor.line_count();
                let row = row.min(line_count.saturating_sub(1));
                let line_len = app.editor.line(row).map(|line| line.chars().count()).unwrap_or(0);
                let col = col.min(line_len);
                if app.editor.has_selection() {
                    app.editor.cancel_selection();
                }
                if app.state.config.editor.mode == EditingMode::Vim && app.editor.vim.mode.is_visual() {
                    app.editor.vim.mode = VimMode::Normal;
                    update_cursor_style(app);
                }
                move_editor_cursor_to(app, row, col);
                if app.state.config.editor.mode == EditingMode::Helix {
                    helix_reset_input(app);
                    let offset = app.editor.helix_offset(Position::new(row, col));
                    app.editor.helix_set_selections(vec![crate::editor::HelixSelection::caret(offset)], 0);
                }
                app.editor.mouse_button_held = true;
                app.editor.mouse_drag_start = Some((row as u16, col as u16));
                app.editor.last_mouse_y = mouse_y; // Initialize to prevent stale auto-scroll
                app.editor.last_mouse_x = mouse_x;
                app.update_editor_block();
            }
        }
        MouseEventKind::Down(MouseButton::Right) => {
            open_context_menu_at_pointer(app, mouse_x, mouse_y);
        }
        MouseEventKind::Up(MouseButton::Left) => {
            let dragged = app.editor.mouse_button_held;
            app.editor.mouse_button_held = false;
            app.editor.mouse_drag_start = None;
            if dragged {
                copy_pointer_selection(app);
            }
        }
        MouseEventKind::Drag(MouseButton::Left) => {
            if app.editor.mouse_button_held {
                app.editor.last_mouse_y = mouse_y;
                app.editor.last_mouse_x = mouse_x;
                if app.state.config.editor.mode == EditingMode::Helix {
                    if let Some((row, col)) = app.screen_to_editor_coords(mouse_x, mouse_y) {
                        let (anchor_row, anchor_col) = app.editor.mouse_drag_start.unwrap_or((row as u16, col as u16));
                        let anchor = app.editor.helix_offset(Position::new(anchor_row as usize, anchor_col as usize));
                        let head = app.editor.helix_offset(Position::new(row, col));
                        app.editor.helix_set_selections(vec![crate::editor::HelixSelection { anchor, head }], 0);
                        handle_auto_scroll(app, mouse_y);
                    }
                    return;
                }
                let can_start_selection = app.state.config.editor.mode == EditingMode::Standard || app.editor.vim.mode == VimMode::Normal;
                if !app.editor.has_selection() && can_start_selection {
                    if app.state.config.editor.mode == EditingMode::Vim {
                        app.editor.vim.mode = VimMode::Visual;
                        update_cursor_style(app);
                        app.editor.set_inclusive_selection(true);
                    } else {
                        app.editor.set_inclusive_selection(false);
                    }
                    app.editor.start_selection();
                    // A pointer selection leaves the live editor's blocks rendered and is painted over them.
                    app.editor.set_pointer_selection(true);
                    app.update_editor_block();
                }
                if app.editor.has_selection() {
                    handle_auto_scroll(app, mouse_y);
                }
                if let Some((row, col)) = app.screen_to_editor_coords(mouse_x, mouse_y) {
                    let line_count = app.editor.line_count();
                    let row = row.min(line_count.saturating_sub(1));
                    let line_len = app.editor.line(row).map(|line| line.chars().count()).unwrap_or(0);
                    let col = col.min(line_len);
                    move_editor_cursor_to(app, row, col);
                }
            }
        }
        MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if wheel_scroll_side_panels(app, mouse_x, mouse_y, matches!(mouse.kind, MouseEventKind::ScrollDown)) => {}
        // The same wheel queue as the rendered note: recorded here, applied once by the next frame.
        MouseEventKind::ScrollUp => app.editor.wheel.push(false),
        MouseEventKind::ScrollDown => app.editor.wheel.push(true),
        _ => {}
    }
}

/// The button was released after a drag: put the selected text on the system clipboard (like a terminal's own
/// selection does), in whichever editing mode made it. The editor's paste register is left alone.
fn copy_pointer_selection(app: &mut App) {
    if app.state.config.editor.mode == EditingMode::Helix {
        if app.editor.helix_primary().is_some_and(|selection| selection.anchor != selection.head) {
            let text = app.editor.helix_selected_texts().join("\n");
            let _ = app.clipboard().set_text(&text);
        }
        return;
    }
    app.editor.copy_selection_to_port();
}

pub(super) fn handle_auto_scroll(app: &mut App, mouse_y: u16) {
    let direction = app.get_auto_scroll_direction(mouse_y);
    if direction == 0 {
        return;
    }
    perform_auto_scroll(app, direction);
}

/// Continuous auto-scroll when mouse is held near edges (called from main loop)
pub(super) fn handle_continuous_auto_scroll(app: &mut App) {
    if app.editor.mode == Mode::Normal {
        app.tick_content_drag_scroll();
        return;
    }
    let direction = app.get_auto_scroll_direction(app.editor.last_mouse_y);
    if direction == 0 {
        return;
    }
    perform_auto_scroll(app, direction);
}

/// Perform the actual scrolling in the given direction: the viewport moves one screen row (through the shared
/// row-viewport code) and the cursor follows it one visual row.
pub(super) fn perform_auto_scroll(app: &mut App, direction: i8) {
    // The live editor measures rows in rendered blocks, so one visual row of scrolling is not one source line:
    // the selection head is re-resolved from the pointer's cell instead of stepping the cursor.
    if app.editor.live_rows().is_some() && !matches!(app.state.config.editor.mode, EditingMode::Helix) {
        app.editor.scroll_rows(i32::from(direction.signum()));
        app.editor.editor_scroll_top = app.editor.scroll_offset();
        if let Some((row, col)) = app.screen_to_editor_coords_clamped(app.editor.last_mouse_x, app.editor.last_mouse_y) {
            let row = row.min(app.editor.line_count().saturating_sub(1));
            let col = col.min(app.editor.line(row).map_or(0, |line| line.chars().count()));
            move_editor_cursor_to(app, row, col);
        }
        return;
    }
    let before = (app.editor.scroll_offset(), app.editor.scroll_clip());
    app.editor.scroll_rows(if direction < 0 { -1 } else { 1 });
    let scrolled = (app.editor.scroll_offset(), app.editor.scroll_clip()) != before;
    // At the end of the document the view cannot scroll further, but a drag held below the text still extends down.
    if !scrolled && direction < 0 {
        return;
    }
    app.editor.editor_scroll_top = app.editor.scroll_offset();
    let movement = if direction < 0 { CursorMove::Up } else { CursorMove::Down };
    if app.state.config.editor.mode == EditingMode::Helix {
        app.editor.helix_move(movement, true);
    } else {
        app.editor.move_cursor(movement);
    }
}

/// Move editor cursor to specific row/col position
pub(super) fn move_editor_cursor_to(app: &mut App, target_row: usize, target_col: usize) {
    app.editor.set_cursor_no_scroll(target_row, target_col);
}

fn handle_task_view_mouse(app: &mut App, mouse: crossterm::event::MouseEvent) {
    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            if let Some(&(kind, _)) = app.tasks.filter_hits.iter().find(|(_, rect)| contains(*rect, mouse.column, mouse.row)) {
                app.tasks.text_input_active = false;
                app.cycle_task_filter(kind);
                return;
            }
            let Some(hit) = app.tasks.row_hits.iter().copied().find(|hit| contains(hit.row, mouse.column, mouse.row)) else {
                return;
            };
            app.tasks.text_input_active = false;
            app.task_select(hit.position);
            if contains(hit.checkbox, mouse.column, mouse.row) {
                app.toggle_task_from_view();
            }
        }
        MouseEventKind::ScrollUp if contains(app.tasks.list_area, mouse.column, mouse.row) => app.task_move_selection(-1),
        MouseEventKind::ScrollDown if contains(app.tasks.list_area, mouse.column, mouse.row) => app.task_move_selection(1),
        _ => {}
    }
}

fn contains(rect: Rect, column: u16, row: u16) -> bool {
    column >= rect.x && column < rect.x.saturating_add(rect.width) && row >= rect.y && row < rect.y.saturating_add(rect.height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::AppDependencies;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

    struct SidebarApp {
        app: App,
        root: PathBuf,
    }

    impl SidebarApp {
        fn new() -> Self {
            let id = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("ekphos-sidebar-mouse-{}-{id}", std::process::id()));
            let vault = root.join("vault");
            fs::create_dir_all(&vault).unwrap();
            let alpha_path = vault.join("Alpha.md");
            fs::write(&alpha_path, "# Alpha\n\nAlpha body").unwrap();
            fs::write(vault.join("Beta.md"), "# Beta\n\nBeta body").unwrap();
            fs::write(vault.join("Board.canvas"), r#"{"nodes":[],"edges":[]}"#).unwrap();
            let config = Config { general: crate::config::GeneralConfig { welcome_shown: false, check_updates: false, ..Default::default() }, ..Default::default() };
            let dependencies = AppDependencies::headless(root.join("config"), root.join("cache"));
            let mut app = App::new_injected(config, vault, None, dependencies);
            app.state.show_welcome = false;
            app.state.show_changelog = false;
            app.state.dialog = DialogState::None;
            app.state.sidebar_area = Rect::new(0, 0, 30, 20);
            app.state.content_area = Rect::new(30, 0, 50, 20);
            assert!(app.select_note_by_path(&alpha_path));
            Self { app, root }
        }

        fn beta_sidebar_index(&self) -> usize {
            self.app
                .vault
                .sidebar_items
                .iter()
                .position(|item| match item.kind {
                    SidebarItemKind::Note { note_id } => self.app.vault.notes.iter().any(|note| note.id == note_id && note.title == "Beta"),
                    SidebarItemKind::Folder(_) => false,
                })
                .unwrap()
        }

        fn beta_click(&self, kind: MouseEventKind) -> crossterm::event::MouseEvent {
            crossterm::event::MouseEvent { kind, column: 1, row: self.beta_sidebar_index() as u16 + 3 /* the list starts under the toolbar and divider rows */, modifiers: KeyModifiers::NONE }
        }
    }

    #[test]
    fn clicking_inside_a_pane_moves_the_focus_highlight_there() {
        let mut fixture = SidebarApp::new();
        fixture.app.state.outline_area = Rect::new(80, 0, 20, 20);
        fixture.app.state.focus = Focus::Outline;
        let click = |column, row| crossterm::event::MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column, row, modifiers: KeyModifiers::NONE };
        handle_mouse_event(&mut fixture.app, click(55, 18));
        assert_eq!(fixture.app.state.focus, Focus::Content, "click in contents focuses contents");
        handle_mouse_event(&mut fixture.app, click(90, 18));
        assert_eq!(fixture.app.state.focus, Focus::Outline, "click on empty outline space focuses outline");
        handle_mouse_event(&mut fixture.app, click(5, 18));
        assert_eq!(fixture.app.state.focus, Focus::Sidebar, "click on empty sidebar space focuses sidebar");
    }

    #[test]
    fn held_left_right_stops_at_the_outer_panes_but_a_fresh_press_wraps() {
        let mut fixture = SidebarApp::new();
        let right = crossterm::event::KeyEvent::new(KeyCode::Right, KeyModifiers::NONE);
        fixture.app.state.focus = Focus::Sidebar;
        for _ in 0..5 {
            super::super::event_loop::note_key_repeat(&mut fixture.app, right);
            fixture.app.toggle_focus(false);
        }
        assert_eq!(fixture.app.state.focus, Focus::Outline, "held right stops at the outline");
        fixture.app.state.last_key_press = None;
        super::super::event_loop::note_key_repeat(&mut fixture.app, right);
        fixture.app.toggle_focus(false);
        assert_eq!(fixture.app.state.focus, Focus::Sidebar, "a fresh press still wraps");
    }

    #[test]
    fn wheel_scrolls_the_hovered_pane_without_changing_focus_or_selection() {
        let mut fixture = SidebarApp::new();
        fixture.app.state.focus = Focus::Content;
        let selected = fixture.app.vault.selected_sidebar_index;
        handle_mouse_event(&mut fixture.app, crossterm::event::MouseEvent { kind: MouseEventKind::ScrollDown, column: 2, row: 5, modifiers: KeyModifiers::NONE });
        assert_eq!(fixture.app.vault.sidebar_scroll, crate::ui::scroll::WHEEL_STEP);
        assert_eq!(fixture.app.vault.selected_sidebar_index, selected);
        assert_eq!(fixture.app.state.focus, Focus::Content);
        let cursor = fixture.app.document.content_cursor;
        fixture.app.state.focus = Focus::Sidebar;
        handle_mouse_event(&mut fixture.app, crossterm::event::MouseEvent { kind: MouseEventKind::ScrollDown, column: 40, row: 5, modifiers: KeyModifiers::NONE });
        assert!(fixture.app.document.content_viewport_pinned && fixture.app.document.content_wheel.is_pending());
        assert_eq!(fixture.app.vault.sidebar_scroll, crate::ui::scroll::WHEEL_STEP);
        assert_eq!(fixture.app.document.content_cursor, cursor);
        assert_eq!(fixture.app.state.focus, Focus::Sidebar);
    }

    impl Drop for SidebarApp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn double_clicking_a_sidebar_note_opens_it_in_content() {
        let mut fixture = SidebarApp::new();
        let down = fixture.beta_click(MouseEventKind::Down(MouseButton::Left));
        let up = fixture.beta_click(MouseEventKind::Up(MouseButton::Left));

        handle_mouse_event(&mut fixture.app, down);
        handle_mouse_event(&mut fixture.app, up);
        handle_mouse_event(&mut fixture.app, down);

        assert_eq!(fixture.app.current_note().map(|note| note.title.as_str()), Some("Beta"));
        assert_eq!(fixture.app.current_body(), Some("# Beta\n\nBeta body"));
        assert_eq!(fixture.app.state.focus, Focus::Content);
    }

    #[test]
    fn enter_opens_highlighted_sidebar_note_when_document_selection_is_stale() {
        let mut fixture = SidebarApp::new();
        let beta_index = fixture.beta_sidebar_index();
        fixture.app.vault.selected_sidebar_index = beta_index;
        fixture.app.state.focus = Focus::Sidebar;
        assert_eq!(fixture.app.current_note().map(|note| note.title.as_str()), Some("Alpha"));

        let should_quit = handle_normal_mode(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        assert!(!should_quit);
        assert_eq!(fixture.app.current_note().map(|note| note.title.as_str()), Some("Beta"));
        assert_eq!(fixture.app.current_body(), Some("# Beta\n\nBeta body"));
        assert_eq!(fixture.app.state.focus, Focus::Content);
    }

    #[test]
    fn failed_sidebar_note_activation_keeps_keyboard_focus_in_sidebar() {
        let mut fixture = SidebarApp::new();
        let beta_index = fixture.beta_sidebar_index();
        let beta_path = fixture.app.vault.notes.iter().find(|note| note.title == "Beta").and_then(|note| note.file_path.clone()).unwrap();
        fs::remove_file(beta_path).unwrap();
        fixture.app.vault.selected_sidebar_index = beta_index;
        fixture.app.state.focus = Focus::Sidebar;

        execute_app_command(&mut fixture.app, AppCommand::Activate);

        assert_eq!(fixture.app.current_note().map(|note| note.title.as_str()), Some("Alpha"));
        assert_eq!(fixture.app.state.focus, Focus::Sidebar);
    }

    #[test]
    fn canvas_local_keys_leave_global_zen_binding_intact() {
        let mut fixture = SidebarApp::new();
        assert!(fixture.app.select_note_by_path(&fixture.root.join("vault/Board.canvas")));
        fixture.app.state.focus = Focus::Content;

        handle_normal_mode(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert!(fixture.app.state.zen_mode);

        handle_normal_mode(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert!(!fixture.app.state.zen_mode);
        handle_normal_mode(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::Char('u'), KeyModifiers::NONE));
        assert_eq!(fixture.app.state.status_message.as_deref(), Some("Nothing to undo"));
        handle_normal_mode(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::F(3), KeyModifiers::NONE));
        assert!(fixture.app.structured.canvas.shortcuts_expanded);

        let zoom = fixture.app.structured.canvas.zoom;
        handle_normal_mode(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE));
        handle_normal_mode(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        assert!(fixture.app.structured.canvas.zoom > zoom);
    }

    #[test]
    fn canvas_overlay_consumes_clicks_outside_the_content_panel() {
        let mut fixture = SidebarApp::new();
        assert!(fixture.app.select_note_by_path(&fixture.root.join("vault/Board.canvas")));
        fixture.app.state.focus = Focus::Content;
        fixture.app.structured.canvas.view_area = fixture.app.state.content_area;
        assert!(fixture.app.canvas_open_context_menu(ratatui::layout::Position::new(40, 5), crate::app::CanvasMenuTarget::Background));

        let sidebar_click = fixture.beta_click(MouseEventKind::Down(MouseButton::Left));
        handle_mouse_event(&mut fixture.app, sidebar_click);

        assert_eq!(fixture.app.current_note().map(|note| note.title.as_str()), Some("Board"));
        assert_eq!(fixture.app.state.focus, Focus::Content);
        assert!(!fixture.app.canvas_overlay_active());
    }

    #[test]
    fn canvas_redo_does_not_run_behind_an_open_overlay() {
        let mut fixture = SidebarApp::new();
        assert!(fixture.app.select_note_by_path(&fixture.root.join("vault/Board.canvas")));
        fixture.app.state.focus = Focus::Content;
        fixture.app.structured.canvas.view_area = fixture.app.state.content_area;
        let document = fixture.app.structured.canvas.document.clone().unwrap();
        fixture.app.structured.canvas.redo.push(document);
        assert!(fixture.app.canvas_open_add_menu());

        handle_normal_mode(&mut fixture.app, crossterm::event::KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));

        assert!(fixture.app.canvas_overlay_active());
        assert_eq!(fixture.app.structured.canvas.redo.len(), 1);
    }
}
