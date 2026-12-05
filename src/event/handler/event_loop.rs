use super::*;

/// Emit a terminal control command to the controlling terminal.
///
/// We avoid `std::io::stdout()` here: on Unix the process's stdout is redirected
/// to `/dev/null` at startup (see `terminal_writer` in `main.rs`) so stray
/// library output can't corrupt the alternate screen. Cursor-style escapes are
/// therefore sent straight to `/dev/tty`, the same terminal crossterm uses for
/// its own I/O. The `/dev/tty` handle is opened once and reused.
#[cfg(unix)]
pub(super) fn write_term_control(cmd: impl crossterm::Command) {
    use std::sync::{Mutex, OnceLock};
    static TTY: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    let tty = TTY.get_or_init(|| std::fs::OpenOptions::new().write(true).open("/dev/tty").ok().map(Mutex::new));
    if let Some(tty) = tty {
        if let Ok(mut tty) = tty.lock() {
            let _ = crossterm::execute!(*tty, cmd);
            return;
        }
    }
    let _ = crossterm::execute!(std::io::stdout(), cmd);
}

#[cfg(not(unix))]
pub(super) fn write_term_control(cmd: impl crossterm::Command) {
    let _ = crossterm::execute!(std::io::stdout(), cmd);
}

pub(super) fn update_cursor_style(app: &mut App) {
    let terminal_style = match (app.state.config.editor.mode, app.editor.vim.mode) {
        (EditingMode::Standard, _) | (EditingMode::Vim, VimMode::Insert) => SetCursorStyle::SteadyBar,
        (EditingMode::Vim, VimMode::Replace) => SetCursorStyle::SteadyUnderScore,
        (EditingMode::Vim, _) | (EditingMode::Helix, _) => SetCursorStyle::SteadyBlock,
    };
    write_term_control(terminal_style);
    let editor_shape = match (app.state.config.editor.mode, app.editor.vim.mode) {
        (EditingMode::Standard, _) | (EditingMode::Vim, VimMode::Insert) => CursorShape::Bar,
        (EditingMode::Vim, VimMode::Replace) => CursorShape::Underline,
        (EditingMode::Vim, _) | (EditingMode::Helix, _) => CursorShape::Block,
    };
    app.editor.set_cursor_shape(editor_shape);
}

/// The pointer shape to write now, if any, for the pointer's last known cell: the hand over anything clickable,
/// the I-beam over text, the arrow elsewhere. `None` when the shape is unchanged or the terminal does not support
/// OSC 22. Records the shape as shown.
pub(super) fn next_pointer_shape(app: &mut App) -> Option<crate::pointer::PointerShape> {
    if !app.state.pointer.supported() {
        return None;
    }
    let (column, row) = app.state.pointer.last_cell()?;
    let shape = ui::regions::pointer_shape_at(app, column, row);
    app.state.pointer.change_to(shape)
}

/// Write the pointer shape if it changed (see [`next_pointer_shape`]).
pub(super) fn refresh_pointer_shape(app: &mut App) {
    if let Some(shape) = next_pointer_shape(app) {
        write_term_control(crate::pointer::SetPointerShape(shape));
    }
}

/// Activate the currently selected text link, wiki link, or inline image.
/// Returns false when the content item has no selectable target.
pub(super) fn open_selected_content_target(app: &mut App) -> bool {
    let Some(link) = app.current_selected_link() else {
        return false;
    };
    match link {
        LinkInfo::Markdown { url, .. } => app.open_link(&url),
        LinkInfo::Image { path, .. } => app.open_path_or_url(&path),
        LinkInfo::Wiki { target, heading, is_valid, .. } => {
            if is_valid {
                app.navigate_to_wiki_link_with_heading(&target, heading.as_deref());
            } else {
                app.editor.pending_wiki_target = Some(target);
                app.state.dialog = DialogState::CreateWikiNote;
            }
        }
    }
    true
}

pub fn run_app(terminal: &mut Terminal<CrosstermBackend<Box<dyn io::Write>>>, app: &mut App) -> io::Result<()> {
    let mut needs_render = true;
    loop {
        let background = app.poll_background();
        needs_render |= background.redraw;
        if needs_render {
            terminal.draw(|f| ui::render(f, app))?;
            refresh_pointer_shape(app);
            app.reclaim_memory_if_requested();
            needs_render = false;
            // Rendering can enqueue background work (for example, LaTeX or
            // image decoding). Poll it before deciding that it is safe to
            // block waiting for the next input event.
            continue;
        }
        if background.has_work {
            if event::poll(background.poll_timeout)? {
                if process_events(terminal, app, &mut needs_render)? {
                    app.flush_design();
                    return Ok(());
                }
            } else if app.editor.mouse_button_held && app.editor.mode == Mode::Edit && (app.editor.has_selection() || (app.state.config.editor.mode == EditingMode::Helix && app.editor.helix_primary().is_some_and(|selection| selection.anchor != selection.head))) {
                handle_continuous_auto_scroll(app);
                needs_render = true;
            }
        } else if process_events(terminal, app, &mut needs_render)? {
            app.flush_design();
            return Ok(());
        }
    }
}

/// Same key again within this window = OS auto-repeat (initial repeat delay is far longer than a double tap is short).
const KEY_REPEAT_WINDOW: std::time::Duration = std::time::Duration::from_millis(200);

/// Record whether this key press is an auto-repeat of a held key (`app.state.key_is_repeat`).
pub(super) fn note_key_repeat(app: &mut App, key: crossterm::event::KeyEvent) {
    let now = std::time::Instant::now();
    app.state.key_is_repeat = key.kind == KeyEventKind::Repeat || app.state.last_key_press.is_some_and(|(code, at)| code == key.code && now.duration_since(at) < KEY_REPEAT_WINDOW);
    app.state.last_key_press = Some((key.code, now));
}

pub(super) fn process_events(_terminal: &mut Terminal<CrosstermBackend<Box<dyn io::Write>>>, app: &mut App, needs_render: &mut bool) -> io::Result<bool> {
    // Drain every immediately-available event before redrawing, so a wheel/trackpad burst costs one frame and
    // the viewport never lags behind it. The caps only bound the time before the next frame under a flood.
    const MAX_EVENTS_PER_BATCH: u16 = 1024;
    const MAX_BATCH_TIME: std::time::Duration = std::time::Duration::from_millis(12);
    let started = std::time::Instant::now();
    let mut count = 0u16;
    loop {
        let event = event::read()?;
        count += 1;
        *needs_render = true;
        match event {
            Event::FocusGained => {
                app.reload_on_focus();
                app.state.needs_full_clear = true;
            }
            // Held keys arrive as repeated presses (or Repeat events on terminals that report them).
            Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
                note_key_repeat(app, key);
                if handle_key_event(app, key)? {
                    return Ok(true);
                }
            }
            Event::Mouse(mouse) => {
                app.state.pointer.remember_cell(mouse.column, mouse.row);
                handle_mouse_event(app, mouse);
            }
            // No mouse events arrive once the pointer leaves the window, so drop the hover-line tint here.
            Event::FocusLost => {
                app.editor.set_hover_row(None);
            }
            Event::Paste(text) => handle_paste_event(app, text),
            Event::Resize(_, _) => {}
            _ => {}
        }
        if count >= MAX_EVENTS_PER_BATCH || started.elapsed() >= MAX_BATCH_TIME || !event::poll(std::time::Duration::ZERO)? {
            break;
        }
    }
    refresh_pointer_shape(app);
    Ok(false)
}
