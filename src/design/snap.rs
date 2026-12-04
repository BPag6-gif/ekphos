//! Junction merging: connect a scratch drawing to the committed box drawing around it, disconnect
//! neighbours of erased cells, and normalise the touched glyphs. A port of asciiflow's `snap.ts` (MIT; see
//! the module docs of [`crate::design`]).

use std::collections::{BTreeSet, HashSet};

use super::glyphs::{connect, connectable, connects, disconnect, glyph_for, is_arrow, is_box};
use super::{Dir, Grid, Layer, Pos};

/// The corrections to merge into `scratch` (and onto committed neighbours) so it joins what is already
/// drawn. Cells in `protect` (content being moved) are never normalised.
pub fn snap(scratch: &Layer, committed: &Grid, protect: &HashSet<Pos>) -> Layer {
    let mut layer = Layer::default();
    for (&position, &value) in scratch.iter() {
        if !is_box(value) {
            continue;
        }
        for direction in Dir::ALL {
            let adjacent = direction.step(position);
            // Don't snap to other scratch box drawing characters.
            if scratch.has(adjacent) {
                continue;
            }
            let adjacent_value = committed.get(adjacent);
            if !is_box(adjacent_value) {
                continue;
            }
            // Connect to adjacent box drawing characters.
            if connects(adjacent_value, direction.opposite()) && !connects(value, direction) && connectable(value, direction) {
                let current = layer.get(position).or_else(|| scratch.get(position)).unwrap_or(' ');
                layer.set(position, connect(current, direction));
            }
            // Connect adjacent box drawing characters to this one, accumulating so a cell gaining several
            // connections in one pass keeps all of them.
            let current_adjacent = layer.get(adjacent).unwrap_or(adjacent_value);
            if connects(value, direction) && !connects(current_adjacent, direction.opposite()) && connectable(current_adjacent, direction.opposite()) {
                layer.set(adjacent, connect(current_adjacent, direction.opposite()));
            }
        }
    }
    // Unsnap from any characters that have been deleted.
    for (&position, &value) in scratch.iter() {
        if value != ' ' {
            continue;
        }
        for direction in Dir::ALL {
            let adjacent = direction.step(position);
            if scratch.has(adjacent) {
                continue;
            }
            let adjacent_value = committed.get(adjacent);
            if !is_box(adjacent_value) {
                continue;
            }
            let current_adjacent = layer.get(adjacent).unwrap_or(adjacent_value);
            if connects(current_adjacent, direction.opposite()) {
                layer.set(adjacent, disconnect(current_adjacent, direction.opposite()));
            }
        }
    }
    // Normalisation: make each touched line/junction glyph match the neighbours it actually connects to.
    let state_at = |layer: &Layer, position: Pos| -> Option<char> {
        if let Some(value) = layer.get(position) {
            return (value != ' ').then_some(value);
        }
        if let Some(value) = scratch.get(position) {
            return (value != ' ').then_some(value);
        }
        let value = committed.get(position);
        (value != ' ').then_some(value)
    };
    let mut candidates = BTreeSet::new();
    for position in scratch.positions() {
        for candidate in std::iter::once(position).chain(Dir::ALL.map(|direction| direction.step(position))) {
            if !protect.contains(&candidate) {
                candidates.insert(candidate);
            }
        }
    }
    // Two passes so a correction on one cell can inform its neighbour.
    for _ in 0..2 {
        for &position in &candidates {
            let Some(value) = state_at(&layer, position) else { continue };
            if !is_box(value) || is_arrow(value) {
                continue;
            }
            let mask = Dir::ALL.iter().filter(|direction| state_at(&layer, direction.step(position)).is_some_and(|neighbour| is_box(neighbour) && connects(neighbour, direction.opposite()))).fold(0u8, |mask, direction| mask | direction.bit());
            if let Some(glyph) = glyph_for(mask) {
                if glyph != value {
                    layer.set(position, glyph);
                }
            }
        }
    }
    layer
}
