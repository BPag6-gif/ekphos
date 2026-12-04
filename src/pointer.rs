//! Mouse pointer shapes through the kitty pointer-shapes protocol (OSC 22).
//!
//! `https://sw.kovidgoyal.net/kitty/pointer-shapes/`: `ESC ] 22 ; <name> ESC \` sets the pointer shape the terminal
//! shows while the mouse is over its window. The UI decides the shape per region (see `ui::regions`); this module
//! only knows the three shapes ekphos uses, the escape sequence for each, whether the terminal is known to
//! understand it, and "emit only on change".
use std::fmt;

/// The pointer shapes ekphos uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PointerShape {
    /// The terminal's normal arrow.
    #[default]
    Default,
    /// The hand: over anything that reacts to a click.
    Pointer,
    /// The I-beam: over text.
    Text,
    /// The crosshair: over a drawing surface (design canvas).
    Crosshair,
}

impl PointerShape {
    /// The CSS cursor name kitty expects.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Pointer => "pointer",
            Self::Text => "text",
            Self::Crosshair => "crosshair",
        }
    }
}

/// The OSC 22 sequence that sets `shape`.
pub fn osc22(shape: PointerShape) -> String {
    format!("\x1b]22;{}\x1b\\", shape.name())
}

/// Whether a terminal advertised by these environment values understands OSC 22: kitty (>= 0.31), Ghostty and foot
/// do. `EKPHOS_POINTER_SHAPES=0|off` forces it off, `1|on` forces it on. Inside tmux/screen the sequence would be
/// swallowed (or worse, printed), so it stays off there unless forced on.
pub fn detect_support(env: impl Fn(&str) -> Option<String>) -> bool {
    if let Some(forced) = env("EKPHOS_POINTER_SHAPES") {
        return matches!(forced.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes");
    }
    if env("TMUX").is_some_and(|value| !value.is_empty()) || env("STY").is_some_and(|value| !value.is_empty()) {
        return false;
    }
    let term = env("TERM").unwrap_or_default();
    let program = env("TERM_PROGRAM").unwrap_or_default().to_ascii_lowercase();
    env("KITTY_WINDOW_ID").is_some_and(|value| !value.is_empty()) || term.contains("kitty") || term.contains("ghostty") || term == "foot" || term.starts_with("foot-") || program == "ghostty" || program == "kitty"
}

/// [`detect_support`] against the real environment, computed once.
pub fn terminal_supports_pointer_shapes() -> bool {
    use std::sync::OnceLock;
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| detect_support(|name| std::env::var(name).ok()))
}

/// A crossterm command that sets the pointer shape. It writes nothing on terminals that do not support OSC 22.
#[derive(Debug, Clone, Copy)]
pub struct SetPointerShape(pub PointerShape);

impl crossterm::Command for SetPointerShape {
    fn write_ansi(&self, f: &mut impl fmt::Write) -> fmt::Result {
        if terminal_supports_pointer_shapes() {
            f.write_str(&osc22(self.0))
        } else {
            Ok(())
        }
    }

    #[cfg(windows)]
    fn execute_winapi(&self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Which shape the terminal is showing, and whether it may be changed at all.
#[derive(Debug, Clone, Copy)]
pub struct PointerState {
    supported: bool,
    current: PointerShape,
    /// The last pointer cell seen, so a re-render can re-evaluate the shape under a stationary pointer.
    last_cell: Option<(u16, u16)>,
}

impl PointerState {
    pub fn new(supported: bool) -> Self {
        Self { supported, current: PointerShape::Default, last_cell: None }
    }

    pub fn supported(&self) -> bool {
        self.supported
    }

    pub fn current(&self) -> PointerShape {
        self.current
    }

    pub fn last_cell(&self) -> Option<(u16, u16)> {
        self.last_cell
    }

    pub fn remember_cell(&mut self, column: u16, row: u16) {
        self.last_cell = Some((column, row));
    }

    /// Record `shape` as the wanted one. Returns the shape to emit, or `None` when nothing needs to be written:
    /// the terminal does not support OSC 22, or it already shows `shape`.
    pub fn change_to(&mut self, shape: PointerShape) -> Option<PointerShape> {
        if !self.supported || self.current == shape {
            return None;
        }
        self.current = shape;
        Some(shape)
    }
}

impl Default for PointerState {
    fn default() -> Self {
        Self::new(terminal_supports_pointer_shapes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).to_string())
    }

    #[test]
    fn osc22_follows_the_kitty_pointer_shapes_syntax() {
        assert_eq!(osc22(PointerShape::Pointer), "\x1b]22;pointer\x1b\\");
        assert_eq!(osc22(PointerShape::Text), "\x1b]22;text\x1b\\");
        assert_eq!(osc22(PointerShape::Default), "\x1b]22;default\x1b\\");
    }

    #[test]
    fn support_is_detected_from_the_terminal_environment() {
        assert!(detect_support(env(&[("TERM", "xterm-kitty")])));
        assert!(detect_support(env(&[("KITTY_WINDOW_ID", "3"), ("TERM", "xterm-256color")])));
        assert!(detect_support(env(&[("TERM_PROGRAM", "ghostty")])));
        assert!(!detect_support(env(&[("TERM", "xterm-256color")])));
        assert!(!detect_support(env(&[("TERM_PROGRAM", "Apple_Terminal")])));
        assert!(!detect_support(env(&[])));
    }

    #[test]
    fn multiplexers_and_overrides_win_over_detection() {
        assert!(!detect_support(env(&[("TERM", "xterm-kitty"), ("TMUX", "/tmp/tmux-1/default,1,0")])));
        assert!(!detect_support(env(&[("TERM", "xterm-kitty"), ("EKPHOS_POINTER_SHAPES", "off")])));
        assert!(detect_support(env(&[("TERM", "xterm-256color"), ("EKPHOS_POINTER_SHAPES", "1")])));
        assert!(detect_support(env(&[("TERM", "xterm-kitty"), ("TMUX", "x"), ("EKPHOS_POINTER_SHAPES", "on")])));
    }

    #[test]
    fn a_shape_is_emitted_only_when_it_changes() {
        let mut state = PointerState::new(true);
        assert_eq!(state.change_to(PointerShape::Default), None, "already the default");
        assert_eq!(state.change_to(PointerShape::Pointer), Some(PointerShape::Pointer));
        assert_eq!(state.change_to(PointerShape::Pointer), None, "unchanged");
        assert_eq!(state.change_to(PointerShape::Text), Some(PointerShape::Text));
        assert_eq!(state.change_to(PointerShape::Default), Some(PointerShape::Default));
    }

    #[test]
    fn nothing_is_emitted_when_the_terminal_does_not_support_it() {
        let mut state = PointerState::new(false);
        assert_eq!(state.change_to(PointerShape::Pointer), None);
        assert_eq!(state.change_to(PointerShape::Text), None);
        assert_eq!(state.current(), PointerShape::Default);
    }
}
