//! Box-drawing glyphs and their connections (ported from asciiflow's `characters.ts`, MIT; see the
//! module docs of [`crate::design`]). Connections are a 4-bit mask of [`Dir::bit`]s.

use super::Dir;

pub const H: char = '─';
pub const V: char = '│';
pub const TL: char = '┌';
pub const TR: char = '┐';
pub const BR: char = '┘';
pub const BL: char = '└';
pub const T_DOWN: char = '┬';
pub const T_UP: char = '┴';
pub const T_LEFT: char = '┤';
pub const T_RIGHT: char = '├';
pub const CROSS: char = '┼';
pub const ARROW_LEFT: char = '◀';
pub const ARROW_RIGHT: char = '▶';
pub const ARROW_UP: char = '▲';
pub const ARROW_DOWN: char = '▼';

const U: u8 = 1;
const D: u8 = 2;
const L: u8 = 4;
const R: u8 = 8;

/// The directions a glyph's strokes leave the cell in (0 for anything that is not box drawing).
pub const fn connections(c: char) -> u8 {
    match c {
        TL => D | R,
        TR => D | L,
        BR => U | L,
        BL => U | R,
        H => L | R,
        V => U | D,
        T_DOWN => D | L | R,
        T_UP => U | L | R,
        T_LEFT => U | D | L,
        T_RIGHT => U | D | R,
        CROSS => U | D | L | R,
        ARROW_LEFT => R,
        ARROW_RIGHT => L,
        ARROW_UP => D,
        ARROW_DOWN => U,
        _ => 0,
    }
}

/// The directions a glyph may gain a connection in: every direction for lines, only the tail for arrows.
pub const fn connectables(c: char) -> u8 {
    if is_arrow(c) {
        connections(c)
    } else if is_box(c) {
        U | D | L | R
    } else {
        0
    }
}

pub const fn is_box(c: char) -> bool {
    connections(c) != 0
}

pub const fn is_arrow(c: char) -> bool {
    matches!(c, ARROW_LEFT | ARROW_RIGHT | ARROW_UP | ARROW_DOWN)
}

pub const fn connects(c: char, dir: Dir) -> bool {
    connections(c) & dir.bit() != 0
}

pub const fn connectable(c: char, dir: Dir) -> bool {
    connectables(c) & dir.bit() != 0
}

/// The line/junction glyph connecting exactly `mask` (never an arrow; masks of fewer than two directions
/// have no glyph).
pub const fn glyph_for(mask: u8) -> Option<char> {
    if mask == D | R {
        Some(TL)
    } else if mask == D | L {
        Some(TR)
    } else if mask == U | L {
        Some(BR)
    } else if mask == U | R {
        Some(BL)
    } else if mask == L | R {
        Some(H)
    } else if mask == U | D {
        Some(V)
    } else if mask == D | L | R {
        Some(T_DOWN)
    } else if mask == U | L | R {
        Some(T_UP)
    } else if mask == U | D | L {
        Some(T_LEFT)
    } else if mask == U | D | R {
        Some(T_RIGHT)
    } else if mask == U | D | L | R {
        Some(CROSS)
    } else {
        None
    }
}

/// `c` with an added stroke towards `dir` (unchanged when it already has one or no glyph fits).
pub fn connect(c: char, dir: Dir) -> char {
    if connects(c, dir) || !is_box(c) || is_arrow(c) {
        return c;
    }
    glyph_for(connections(c) | dir.bit()).unwrap_or(c)
}

/// `c` without its stroke towards `dir` (unchanged when it has none, or when removing it would leave a
/// single stroke — asciiflow keeps those as they are).
pub fn disconnect(c: char, dir: Dir) -> char {
    if !connects(c, dir) || is_arrow(c) {
        return c;
    }
    glyph_for(connections(c) & !dir.bit()).unwrap_or(c)
}

/// The pure-ASCII rendering of a glyph (`+-|<>^v`); other characters are unchanged.
pub const fn to_ascii(c: char) -> char {
    match c {
        H => '-',
        V => '|',
        TL | TR | BR | BL | T_DOWN | T_UP | T_LEFT | T_RIGHT | CROSS => '+',
        ARROW_LEFT => '<',
        ARROW_RIGHT => '>',
        ARROW_UP => '^',
        ARROW_DOWN => 'v',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_lookup_is_the_inverse_of_connections_for_lines() {
        for c in [H, V, TL, TR, BR, BL, T_DOWN, T_UP, T_LEFT, T_RIGHT, CROSS] {
            assert_eq!(glyph_for(connections(c)), Some(c), "{c}");
        }
        assert_eq!(glyph_for(U), None);
    }

    #[test]
    fn connect_and_disconnect_follow_asciiflow() {
        assert_eq!(connect(H, Dir::Up), T_UP);
        assert_eq!(connect(TL, Dir::Up), T_RIGHT);
        assert_eq!(connect(T_DOWN, Dir::Up), CROSS);
        assert_eq!(connect(V, Dir::Left), T_LEFT);
        assert_eq!(disconnect(T_UP, Dir::Up), H);
        assert_eq!(disconnect(CROSS, Dir::Down), T_UP);
        assert_eq!(disconnect(H, Dir::Left), H, "a single stroke has no glyph");
        assert_eq!(connect(ARROW_RIGHT, Dir::Up), ARROW_RIGHT);
    }
}
