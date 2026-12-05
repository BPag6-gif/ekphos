use std::io;

use crossterm::cursor::SetCursorStyle;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::{backend::CrosstermBackend, layout::Rect, Terminal};

use crate::app::{App, BlockInsertMode, BlockInsertState, DeleteType, DialogState, Focus, LinkInfo, Mode, SearchPickerState, SidebarItemKind, TaskFilterKind, WikiAutocompleteMode, WikiAutocompleteState};
use crate::clipboard::{self, ClipboardContent};
use crate::config::{Config, EditingMode};
use crate::editor::{CursorMove, CursorShape, Position};
use crate::keybindings::{AppCommand, KeyResolution};
use crate::ui;
use crate::vim::command::{parse_command, Command};
use crate::vim::{FindState, PendingFind, PendingMacro, PendingMark, TextObject, TextObjectScope, VimInputMode, VimMode};

mod annotations;
#[cfg(test)]
mod annotation_tests;
mod commands;
mod context_menu;
mod menu_bar;
#[cfg(test)]
mod menu_bar_tests;
#[cfg(test)]
mod tree_style_tests;
mod tabs;
#[cfg(test)]
mod tabs_tests;
mod design;
mod diagram;
mod dialogs;
mod edit;
mod event_loop;
mod footer;
mod graph;
mod helix;
#[cfg(test)]
mod line_highlight_tests;
#[cfg(test)]
mod live_editor_tests;
mod mouse;
#[cfg(test)]
mod scroll_tests;
#[cfg(test)]
mod selection_tests;
mod search;
mod standard;
mod toolbar;
mod vim_modes;
mod vim_normal;
#[cfg(test)]
mod csv_tests;
#[cfg(test)]
mod pdf_tests;
#[cfg(test)]
mod sheet_tests;
#[cfg(test)]
mod word_tests;

use annotations::*;
use commands::*;
use context_menu::*;
use menu_bar::*;
use tabs::*;
pub use commands::app_command_available;
use design::*;
use diagram::*;
use dialogs::*;
use edit::*;
pub use event_loop::run_app;
use event_loop::{open_selected_content_target, update_cursor_style};
use footer::*;
use graph::*;
use helix::*;
use mouse::*;
use search::*;
use standard::*;
use toolbar::*;
use vim_modes::*;
use vim_normal::*;
