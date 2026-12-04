//! Unicode box-drawing rendering of Mermaid diagrams for terminals that cannot show bitmaps
//! (no graphics protocol, or the halfblocks fallback). Reuses mermaid-svg's parser (its AST
//! is public) and lays the graph out directly on the character grid.
//!
//! Supported: flowchart / graph (all directions, node shapes, edge styles and labels) and
//! sequence diagrams. Anything else is `Err(TextError::Unsupported)`; the caller shows source.

use mermaid_svg::ast::{ArrowKind, Diagram, EdgeHead, EdgeLine, FlowDirection, FlowchartDiagram, NodeShape, NotePosition, SequenceDiagram, SequenceItem};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use std::collections::HashMap;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const NORTH: u8 = 1;
const EAST: u8 = 2;
const SOUTH: u8 = 4;
const WEST: u8 = 8;
const DOTTED: u8 = 1;
const SOLID: u8 = 2;
const THICK: u8 = 3;
const MAX_NODES: usize = 160;
const MAX_CANVAS: usize = 1200;
const LABEL_WRAP: [usize; 2] = [30, 16];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Blank,
    Text,
    Border,
    Edge,
    Arrow,
    Label,
    Muted,
}

#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub ch: char,
    pub role: Role,
}

const BLANK: Cell = Cell { ch: ' ', role: Role::Blank };

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextError {
    Unsupported,
    Parse(String),
}

#[derive(Debug, Clone)]
pub struct TextDiagram {
    pub rows: Vec<Vec<Cell>>,
    pub width: usize,
    /// The diagram is wider than the width it was fitted to.
    pub overflow: bool,
}

impl TextDiagram {
    pub fn height(&self) -> usize {
        self.rows.len()
    }

    /// Plain text, trailing blanks trimmed (tests, debugging).
    #[cfg(test)]
    pub fn plain(&self) -> Vec<String> {
        self.rows.iter().map(|row| row.iter().filter(|cell| cell.ch != '\0').map(|cell| cell.ch).collect::<String>().trim_end().to_string()).collect()
    }

    /// One styled row clipped to columns `from .. from + width`.
    pub fn styled_line(&self, row: usize, from: usize, width: usize, style_of: &dyn Fn(Role) -> Style) -> Line<'static> {
        let Some(cells) = self.rows.get(row) else {
            return Line::default();
        };
        let mut spans: Vec<Span<'static>> = Vec::new();
        let mut run = String::new();
        let mut run_role = Role::Blank;
        for cell in cells.iter().skip(from).take(width) {
            if cell.ch == '\0' {
                continue;
            }
            if cell.role != run_role && !run.is_empty() {
                spans.push(Span::styled(std::mem::take(&mut run), style_of(run_role)));
            }
            run_role = cell.role;
            run.push(cell.ch);
        }
        if !run.is_empty() {
            spans.push(Span::styled(run, style_of(run_role)));
        }
        Line::from(spans)
    }

    fn from_grid(grid: Grid) -> Self {
        let width = grid.w;
        let rows = grid.finish();
        Self { rows, width, overflow: false }
    }

    fn push_text_row(&mut self, text: &str, role: Role) {
        let mut grid = Grid::new(self.width.max(UnicodeWidthStr::width(text)), 1);
        grid.text(0, 0, text, role);
        let row = grid.finish().remove(0);
        if row.len() > self.width {
            for existing in &mut self.rows {
                existing.resize(row.len(), BLANK);
            }
            self.width = row.len();
        }
        self.rows.push(row);
    }
}

/// A plain listing of `source`, for diagram kinds with no text renderer.
pub fn source_listing(source: &str) -> TextDiagram {
    let lines: Vec<String> = source.lines().map(|line| line.replace('\t', "    ")).collect();
    let width = lines.iter().map(|line| UnicodeWidthStr::width(line.as_str())).max().unwrap_or(1).max(1);
    let mut grid = Grid::new(width, lines.len().max(1));
    for (row, line) in lines.iter().enumerate() {
        grid.text(0, row, line, Role::Text);
    }
    TextDiagram::from_grid(grid)
}

/// Lay the diagram out for `max_width` columns. With `hint`, a diagram that cannot fit
/// gets a trailing "open the viewer" row (inline use); without it the caller pans.
pub fn render(source: &str, max_width: usize, hint: bool) -> Result<TextDiagram, TextError> {
    let diagram = match mermaid_svg::parse(source) {
        Ok(diagram) => diagram,
        Err(error) => return Err(TextError::Parse(error.to_string())),
    };
    let mut result = match &diagram {
        Diagram::Flowchart(flow) => render_flowchart(flow, max_width)?,
        Diagram::Sequence(sequence) if !sequence.zenuml => render_sequence(sequence),
        _ => return Err(TextError::Unsupported),
    };
    result.overflow = result.width > max_width;
    if result.overflow && hint {
        let hint = ["→ wider than the screen: press Enter to open the full diagram", "→ press Enter to open the full diagram", "→ Enter opens it in full", "→ Enter: full view"].into_iter().find(|text| UnicodeWidthStr::width(*text) <= max_width).unwrap_or("→ Enter");
        result.push_text_row(hint, Role::Muted);
    }
    Ok(result)
}

// ---------------------------------------------------------------- grid

struct Grid {
    w: usize,
    h: usize,
    cells: Vec<Cell>,
    mask: Vec<u8>,
    style: Vec<u8>,
    fixed: Vec<bool>,
}

impl Grid {
    fn new(w: usize, h: usize) -> Self {
        let n = w * h;
        Self { w, h, cells: vec![BLANK; n], mask: vec![0; n], style: vec![0; n], fixed: vec![false; n] }
    }

    fn index(&self, x: i64, y: i64) -> Option<usize> {
        (x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h).then(|| y as usize * self.w + x as usize)
    }

    fn put(&mut self, x: i64, y: i64, ch: char, role: Role) {
        if let Some(i) = self.index(x, y) {
            self.cells[i] = Cell { ch, role };
            self.fixed[i] = true;
        }
    }

    /// Write `text` starting at (x, y); returns its display width.
    fn text(&mut self, x: i64, y: usize, text: &str, role: Role) -> usize {
        let mut cursor = x;
        for ch in text.chars() {
            let width = ch.width().unwrap_or(0);
            if width == 0 {
                continue;
            }
            self.put(cursor, y as i64, ch, role);
            if width == 2 {
                self.put(cursor + 1, y as i64, '\0', role);
            }
            cursor += width as i64;
        }
        (cursor - x) as usize
    }

    fn link(&mut self, x: i64, y: i64, dirs: u8, style: u8) {
        if let Some(i) = self.index(x, y) {
            if !self.fixed[i] {
                self.mask[i] |= dirs;
                self.style[i] = self.style[i].max(style);
            }
        }
    }

    /// Connect two points on one axis, setting the connection bits on every cell between.
    fn segment(&mut self, from: (i64, i64), to: (i64, i64), style: u8) {
        let (dx, dy) = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
        let (forward, back) = match (dx, dy) {
            (1, 0) => (EAST, WEST),
            (-1, 0) => (WEST, EAST),
            (0, 1) => (SOUTH, NORTH),
            (0, -1) => (NORTH, SOUTH),
            _ => return,
        };
        let (mut x, mut y) = from;
        loop {
            let mut dirs = 0;
            if (x, y) != from {
                dirs |= back;
            }
            if (x, y) != to {
                dirs |= forward;
            }
            self.link(x, y, dirs, style);
            if (x, y) == to {
                break;
            }
            x += dx;
            y += dy;
        }
    }

    fn is_free(&self, x: i64, y: i64) -> bool {
        self.index(x, y).is_some_and(|i| !self.fixed[i] && self.mask[i] == 0 && self.cells[i].ch == ' ')
    }

    fn span_free(&self, x: i64, y: i64, width: usize) -> bool {
        (x - 1..x + width as i64 + 1).all(|cx| self.is_free(cx, y)) && y >= 0
    }

    fn finish(mut self) -> Vec<Vec<Cell>> {
        for i in 0..self.cells.len() {
            if self.fixed[i] || self.mask[i] == 0 {
                continue;
            }
            self.cells[i] = Cell { ch: junction(self.mask[i], self.style[i]), role: Role::Edge };
        }
        self.cells.chunks(self.w.max(1)).map(<[Cell]>::to_vec).collect()
    }
}

fn junction(mask: u8, style: u8) -> char {
    let light = [' ', '│', '─', '└', '│', '│', '┌', '├', '─', '┘', '─', '┴', '┐', '┤', '┬', '┼'];
    let heavy = [' ', '┃', '━', '┗', '┃', '┃', '┏', '┣', '━', '┛', '━', '┻', '┓', '┫', '┳', '╋'];
    match (mask, style) {
        (m, DOTTED) if m == EAST | WEST || m == EAST || m == WEST => '┄',
        (m, DOTTED) if m == NORTH | SOUTH || m == NORTH || m == SOUTH => '┆',
        (m, THICK) => heavy[usize::from(m & 15)],
        (m, _) => light[usize::from(m & 15)],
    }
}

// ---------------------------------------------------------------- flowchart

#[derive(Clone)]
struct FlowEdge {
    from: usize,
    to: usize,
    label: Option<String>,
    line: EdgeLine,
    tail: EdgeHead,
    head: EdgeHead,
}

struct Flow {
    nodes: Vec<(String, NodeShape)>,
    labels: Vec<String>,
    edges: Vec<FlowEdge>,
    direction: FlowDirection,
}

fn clean_label(text: &str) -> Vec<String> {
    let mut text = text.replace("<br/>", "\n").replace("<br />", "\n").replace("<br>", "\n").replace("\\n", "\n");
    text = text.replace("&quot;", "\"").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">");
    let lines: Vec<String> = text.split('\n').map(|line| line.trim().to_string()).collect();
    if lines.iter().all(String::is_empty) {
        vec![String::new()]
    } else {
        lines
    }
}

fn wrap_line(line: &str, width: usize) -> Vec<String> {
    if UnicodeWidthStr::width(line) <= width {
        return vec![line.to_string()];
    }
    let mut out = Vec::new();
    let mut current = String::new();
    for word in line.split_whitespace() {
        let mut word = word.to_string();
        while UnicodeWidthStr::width(word.as_str()) > width {
            let mut head = String::new();
            let mut taken = 0;
            for ch in word.chars() {
                let w = ch.width().unwrap_or(0);
                if taken + w > width {
                    break;
                }
                head.push(ch);
                taken += w;
            }
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            let rest = word[head.len()..].to_string();
            out.push(head);
            word = rest;
        }
        let needed = UnicodeWidthStr::width(current.as_str()) + usize::from(!current.is_empty()) + UnicodeWidthStr::width(word.as_str());
        if needed > width && !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(&word);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn build_flow(diagram: &FlowchartDiagram) -> Result<Flow, TextError> {
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut nodes: Vec<(String, NodeShape)> = Vec::new();
    let mut labels: Vec<String> = Vec::new();
    for node in &diagram.nodes {
        if !index.contains_key(&node.id) {
            index.insert(node.id.clone(), nodes.len());
            nodes.push((node.id.clone(), node.shape));
            labels.push(if node.text.is_empty() { node.id.clone() } else { node.text.clone() });
        }
    }
    let mut edges: Vec<FlowEdge> = Vec::new();
    for edge in &diagram.edges {
        let mut resolve = |id: &String| {
            *index.entry(id.clone()).or_insert_with(|| {
                nodes.push((id.clone(), NodeShape::Rect));
                labels.push(id.clone());
                nodes.len() - 1
            })
        };
        let (from, to) = (resolve(&edge.from), resolve(&edge.to));
        if from == to || edge.line == EdgeLine::Invisible && edge.label.is_none() && false {
            continue;
        }
        let label = edge.label.as_ref().map(|label| clean_label(label).join(" ")).filter(|label| !label.is_empty());
        if let Some(existing) = edges.iter_mut().find(|e| e.from == from && e.to == to && e.line == edge.line && e.head == edge.head && e.tail == edge.tail) {
            if let Some(label) = label {
                existing.label = Some(match existing.label.take() {
                    Some(previous) => format!("{previous} / {label}"),
                    None => label,
                });
            }
            continue;
        }
        edges.push(FlowEdge { from, to, label, line: edge.line, tail: edge.tail, head: edge.head });
    }
    if nodes.len() > MAX_NODES {
        return Err(TextError::Unsupported);
    }
    Ok(Flow { nodes, labels, edges, direction: diagram.direction })
}

fn render_flowchart(diagram: &FlowchartDiagram, max_width: usize) -> Result<TextDiagram, TextError> {
    let flow = build_flow(diagram)?;
    if flow.nodes.is_empty() {
        return Err(TextError::Unsupported);
    }
    let natural = flow.direction;
    let alternate = match natural {
        FlowDirection::LeftRight | FlowDirection::RightLeft => FlowDirection::TopDown,
        _ => FlowDirection::LeftRight,
    };
    let mut best: Option<TextDiagram> = None;
    for wrap in LABEL_WRAP {
        for direction in [natural, alternate] {
            let result = layout_flow(&flow, direction, wrap);
            if result.width <= max_width {
                return Ok(result);
            }
            if best.as_ref().is_none_or(|current| result.width < current.width) {
                best = Some(result);
            }
        }
    }
    // Nothing fits: show the natural direction (the viewer pans it) unless another is much narrower.
    let natural_result = layout_flow(&flow, natural, LABEL_WRAP[0]);
    let best = best.expect("at least one layout attempt");
    Ok(if natural_result.width <= best.width + best.width / 4 { natural_result } else { best })
}

struct LNode {
    real: Option<usize>,
    layer: usize,
    cs: usize,
    ms: usize,
    c: i64,
}

struct Seg {
    upper: usize,
    lower: usize,
    edge: usize,
    first: bool,
    last: bool,
}

struct Route {
    points: Vec<(i64, i64)>,
}

fn is_horizontal(direction: FlowDirection) -> bool {
    matches!(direction, FlowDirection::LeftRight | FlowDirection::RightLeft)
}

fn node_extent(flow: &Flow, node: usize, wrap: usize, horizontal: bool) -> (Vec<String>, usize, usize) {
    let mut lines: Vec<String> = Vec::new();
    for line in clean_label(&flow.labels[node]) {
        lines.extend(wrap_line(&line, wrap));
    }
    let text_width = lines.iter().map(|line| UnicodeWidthStr::width(line.as_str())).max().unwrap_or(0);
    let width = (text_width + 4).max(5);
    let extra = usize::from(matches!(flow.nodes[node].1, NodeShape::Cylinder | NodeShape::LinedCylinder));
    let height = lines.len() + 2 + extra;
    let (cs, ms) = if horizontal { (height, width) } else { (width, height) };
    (lines, cs, ms)
}

fn layout_flow(flow: &Flow, direction: FlowDirection, wrap: usize) -> TextDiagram {
    let horizontal = is_horizontal(direction);
    let flipped = matches!(direction, FlowDirection::RightLeft | FlowDirection::BottomTop);
    let n = flow.nodes.len();

    // ---- break cycles: DFS marks edges that point back at the stack
    let mut out_edges: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, edge) in flow.edges.iter().enumerate() {
        out_edges[edge.from].push(i);
    }
    let mut reversed = vec![false; flow.edges.len()];
    let mut color = vec![0u8; n];
    for root in 0..n {
        if color[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, 0usize)];
        color[root] = 1;
        while let Some((node, next)) = stack.last().copied() {
            if let Some(&edge) = out_edges[node].get(next) {
                stack.last_mut().expect("stack").1 += 1;
                let target = flow.edges[edge].to;
                match color[target] {
                    0 => {
                        color[target] = 1;
                        stack.push((target, 0));
                    }
                    1 => reversed[edge] = true,
                    _ => {}
                }
            } else {
                color[node] = 2;
                stack.pop();
            }
        }
    }
    // upper/lower node of each edge in layering terms
    let pair = |i: usize| if reversed[i] { (flow.edges[i].to, flow.edges[i].from) } else { (flow.edges[i].from, flow.edges[i].to) };

    // ---- layers: longest path, then pull pure sources next to their successors
    let mut indegree = vec![0usize; n];
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..flow.edges.len() {
        let (u, l) = pair(i);
        succ[u].push(l);
        indegree[l] += 1;
    }
    let has_pred: Vec<bool> = indegree.iter().map(|d| *d > 0).collect();
    let mut layer = vec![0usize; n];
    let mut queue: Vec<usize> = (0..n).filter(|v| indegree[*v] == 0).collect();
    let mut order = Vec::with_capacity(n);
    let mut head = 0;
    while head < queue.len() {
        let u = queue[head];
        head += 1;
        order.push(u);
        for &l in &succ[u] {
            layer[l] = layer[l].max(layer[u] + 1);
            indegree[l] -= 1;
            if indegree[l] == 0 {
                queue.push(l);
            }
        }
    }
    for &u in order.iter().rev() {
        if !has_pred[u] && !succ[u].is_empty() {
            layer[u] = succ[u].iter().map(|l| layer[*l]).min().unwrap_or(1).saturating_sub(1);
        }
    }

    // ---- layered graph with dummy nodes for long edges
    let mut lnodes: Vec<LNode> = Vec::new();
    let mut texts: Vec<Vec<String>> = Vec::new();
    for v in 0..n {
        let (lines, cs, ms) = node_extent(flow, v, wrap, horizontal);
        lnodes.push(LNode { real: Some(v), layer: layer[v], cs, ms, c: 0 });
        texts.push(lines);
    }
    let mut segs: Vec<Seg> = Vec::new();
    for i in 0..flow.edges.len() {
        let (u, l) = pair(i);
        let (lu, ll) = (layer[u], layer[l]);
        let mut previous = u;
        for step in lu + 1..ll {
            lnodes.push(LNode { real: None, layer: step, cs: 1, ms: 1, c: 0 });
            let dummy = lnodes.len() - 1;
            segs.push(Seg { upper: previous, lower: dummy, edge: i, first: previous == u, last: false });
            previous = dummy;
        }
        segs.push(Seg { upper: previous, lower: l, edge: i, first: previous == u, last: true });
    }
    let layer_count = lnodes.iter().map(|node| node.layer).max().unwrap_or(0) + 1;
    let mut layers: Vec<Vec<usize>> = vec![Vec::new(); layer_count];
    for (i, node) in lnodes.iter().enumerate() {
        layers[node.layer].push(i);
    }
    let mut up: Vec<Vec<usize>> = vec![Vec::new(); lnodes.len()];
    let mut down: Vec<Vec<usize>> = vec![Vec::new(); lnodes.len()];
    for seg in &segs {
        down[seg.upper].push(seg.lower);
        up[seg.lower].push(seg.upper);
    }

    // ---- order within layers (barycentre sweeps)
    let mut position = vec![0f64; lnodes.len()];
    let refresh = |layers: &Vec<Vec<usize>>, position: &mut Vec<f64>| {
        for layer in layers {
            for (i, &node) in layer.iter().enumerate() {
                position[node] = i as f64;
            }
        }
    };
    refresh(&layers, &mut position);
    for round in 0..6 {
        let downward = round % 2 == 0;
        let range: Vec<usize> = if downward { (1..layer_count).collect() } else { (0..layer_count.saturating_sub(1)).rev().collect() };
        for l in range {
            let neighbours = if downward { &up } else { &down };
            let mut keyed: Vec<(f64, usize)> = layers[l]
                .iter()
                .map(|&node| {
                    let adjacent = &neighbours[node];
                    let key = if adjacent.is_empty() { position[node] } else { adjacent.iter().map(|a| position[*a]).sum::<f64>() / adjacent.len() as f64 };
                    (key, node)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            layers[l] = keyed.into_iter().map(|(_, node)| node).collect();
            for (i, &node) in layers[l].iter().enumerate() {
                position[node] = i as f64;
            }
        }
    }

    // ---- cross coordinates: pack, then pull towards neighbours' centres
    let is_dummy: Vec<bool> = lnodes.iter().map(|node| node.real.is_none()).collect();
    let separation = |a: usize, b: usize| -> i64 {
        let dummies = usize::from(is_dummy[a]) + usize::from(is_dummy[b]);
        match (horizontal, dummies) {
            (true, _) => 1,
            (false, 0) => 3,
            _ => 2,
        }
    };
    for layer in &layers {
        let mut cursor = 0;
        for (i, &node) in layer.iter().enumerate() {
            if i > 0 {
                cursor += separation(layer[i - 1], node);
            }
            lnodes[node].c = cursor;
            cursor += lnodes[node].cs as i64;
        }
    }
    let centre = |lnodes: &Vec<LNode>, node: usize| lnodes[node].c as f64 + (lnodes[node].cs as f64 - 1.0) / 2.0;
    for round in 0..8 {
        let downward = round % 2 == 0;
        let range: Vec<usize> = if downward { (1..layer_count).collect() } else { (0..layer_count.saturating_sub(1)).rev().collect() };
        for l in range {
            let neighbours = if downward { &up } else { &down };
            let layer = layers[l].clone();
            let mut previous_end: Option<i64> = None;
            let mut previous: Option<usize> = None;
            for &node in &layer {
                let adjacent = &neighbours[node];
                let wanted = if adjacent.is_empty() { lnodes[node].c as f64 } else { adjacent.iter().map(|a| centre(&lnodes, *a)).sum::<f64>() / adjacent.len() as f64 - (lnodes[node].cs as f64 - 1.0) / 2.0 };
                let mut c = wanted.round() as i64;
                if let (Some(end), Some(p)) = (previous_end, previous) {
                    c = c.max(end + separation(p, node));
                }
                lnodes[node].c = c;
                previous_end = Some(c + lnodes[node].cs as i64);
                previous = Some(node);
            }
        }
    }
    let min_c = lnodes.iter().map(|node| node.c).min().unwrap_or(0);
    for node in &mut lnodes {
        node.c -= min_c;
    }
    let cross_total = lnodes.iter().map(|node| node.c + node.cs as i64).max().unwrap_or(1) as usize;

    // ---- ports and lanes per gap
    struct Planned {
        seg: usize,
        port_upper: i64,
        port_lower: i64,
        lane: Option<usize>,
    }
    let interior = |node: &LNode| if node.real.is_none() || node.cs < 3 { (node.c, node.c + node.cs as i64 - 1) } else { (node.c + 1, node.c + node.cs as i64 - 2) };
    let mut planned: Vec<Planned> = Vec::with_capacity(segs.len());
    for (i, seg) in segs.iter().enumerate() {
        let (u, l) = (&lnodes[seg.upper], &lnodes[seg.lower]);
        let ((a0, a1), (b0, b1)) = (interior(u), interior(l));
        let (lo, hi) = (a0.max(b0), a1.min(b1));
        let (port_upper, port_lower) = if lo <= hi {
            let c = (lo + hi) / 2;
            (c, c)
        } else {
            let c_upper = (b0 + b1) / 2;
            let c_upper = c_upper.clamp(a0, a1);
            (c_upper, c_upper.clamp(b0, b1))
        };
        planned.push(Planned { seg: i, port_upper, port_lower, lane: None });
    }
    let mut gap_lanes = vec![0usize; layer_count.saturating_sub(1)];
    let mut gap_label = vec![0usize; layer_count.saturating_sub(1)];
    for gap in 0..layer_count.saturating_sub(1) {
        let mut members: Vec<usize> = planned.iter().enumerate().filter(|(_, p)| lnodes[segs[p.seg].upper].layer == gap && p.port_upper != p.port_lower).map(|(i, _)| i).collect();
        members.sort_by_key(|i| planned[*i].port_upper.min(planned[*i].port_lower));
        let mut lanes: Vec<Vec<usize>> = Vec::new();
        for member in members {
            let (a_lo, a_hi) = (planned[member].port_upper.min(planned[member].port_lower), planned[member].port_upper.max(planned[member].port_lower));
            let compatible = |other: usize| {
                let (b_lo, b_hi) = (planned[other].port_upper.min(planned[other].port_lower), planned[other].port_upper.max(planned[other].port_lower));
                if a_hi < b_lo || b_hi < a_lo {
                    return true;
                }
                let (sa, sb) = (&segs[planned[member].seg], &segs[planned[other].seg]);
                (sa.upper == sb.upper && planned[member].port_upper == planned[other].port_upper) || (sa.lower == sb.lower && planned[member].port_lower == planned[other].port_lower)
            };
            match lanes.iter().position(|lane| lane.iter().all(|other| compatible(*other))) {
                Some(slot) => {
                    lanes[slot].push(member);
                    planned[member].lane = Some(slot);
                }
                None => {
                    lanes.push(vec![member]);
                    planned[member].lane = Some(lanes.len() - 1);
                }
            }
        }
        gap_lanes[gap] = lanes.len();
        gap_label[gap] = planned.iter().filter(|p| lnodes[segs[p.seg].upper].layer == gap && segs[p.seg].first).filter_map(|p| flow.edges[segs[p.seg].edge].label.as_ref()).map(|label| UnicodeWidthStr::width(label.as_str())).max().unwrap_or(0);
    }

    // ---- main-axis coordinates
    let mut layer_start = vec![0i64; layer_count];
    let mut layer_end = vec![0i64; layer_count];
    let mut gap_size = vec![0i64; layer_count.saturating_sub(1)];
    let mut cursor = 0i64;
    for l in 0..layer_count {
        layer_start[l] = cursor;
        let extent = layers[l].iter().map(|&node| lnodes[node].ms).max().unwrap_or(1) as i64;
        layer_end[l] = cursor + extent;
        cursor += extent;
        if l + 1 < layer_count {
            let mut size = gap_lanes[l] as i64 + 2;
            if horizontal && gap_label[l] > 0 {
                size = size.max(gap_label[l] as i64 + 3);
            }
            gap_size[l] = size;
            cursor += size;
        }
    }
    let main_total = cursor as usize;
    let (canvas_w, canvas_h) = if horizontal { (main_total, cross_total) } else { (cross_total, main_total) };
    if canvas_w > MAX_CANVAS || canvas_h > MAX_CANVAS {
        return source_overflow(canvas_w.min(MAX_CANVAS + 1));
    }
    let map = |m: i64, c: i64| -> (i64, i64) {
        let m = if flipped { main_total as i64 - 1 - m } else { m };
        if horizontal {
            (m, c)
        } else {
            (c, m)
        }
    };
    let mut grid = Grid::new(canvas_w, canvas_h);

    // ---- nodes
    for node in &lnodes {
        let Some(real) = node.real else { continue };
        let m0 = layer_start[node.layer];
        let (m_lo, m_hi) = (m0, m0 + node.ms as i64 - 1);
        let (p, q) = (map(m_lo, node.c), map(m_hi, node.c + node.cs as i64 - 1));
        let (x, y) = (p.0.min(q.0), p.1.min(q.1));
        let (w, h) = ((p.0 - q.0).unsigned_abs() as usize + 1, (p.1 - q.1).unsigned_abs() as usize + 1);
        draw_node(&mut grid, x, y, w, h, flow.nodes[real].1, &texts[real]);
    }

    // ---- edges
    let mut routes: Vec<Option<Route>> = Vec::with_capacity(planned.len());
    for plan in &planned {
        let seg = &segs[plan.seg];
        let edge = &flow.edges[seg.edge];
        let (u, l) = (&lnodes[seg.upper], &lnodes[seg.lower]);
        let gap = u.layer;
        let start_m = if u.real.is_some() { layer_start[gap] + u.ms as i64 } else { layer_end[gap] - 1 };
        let end_m = if l.real.is_some() { layer_start[gap + 1] - 1 } else { layer_start[gap + 1] };
        let lane_m = plan.lane.map(|lane| layer_end[gap] + 1 + lane as i64);
        let mut pts = vec![(plan.port_upper, start_m)];
        if let Some(lane_m) = lane_m {
            pts.push((plan.port_upper, lane_m));
            pts.push((plan.port_lower, lane_m));
        }
        pts.push((plan.port_lower, end_m));
        let mut mapped: Vec<(i64, i64)> = pts.iter().map(|&(c, m)| map(m, c)).collect();
        mapped.dedup();
        let style = match edge.line {
            EdgeLine::Dotted => DOTTED,
            EdgeLine::Thick => THICK,
            EdgeLine::Invisible => 0,
            _ => SOLID,
        };
        if style != 0 {
            for pair in mapped.windows(2) {
                grid.segment(pair[0], pair[1], style);
            }
        }
        routes.push(Some(Route { points: mapped }));
    }
    for (i, node) in lnodes.iter().enumerate() {
        if node.real.is_some() {
            continue;
        }
        // dummy nodes are straight pass-throughs, but only for edges that are drawn
        let drawn = segs.iter().any(|seg| (seg.upper == i || seg.lower == i) && flow.edges[seg.edge].line != EdgeLine::Invisible);
        if drawn {
            let style = segs.iter().find(|seg| seg.upper == i || seg.lower == i).map_or(SOLID, |seg| match flow.edges[seg.edge].line {
                EdgeLine::Dotted => DOTTED,
                EdgeLine::Thick => THICK,
                _ => SOLID,
            });
            grid.segment(map(layer_start[node.layer], node.c), map(layer_end[node.layer] - 1, node.c), style);
        }
    }
    // arrowheads
    for (plan, route) in planned.iter().zip(&routes) {
        let (seg, Some(route)) = (&segs[plan.seg], route) else { continue };
        let edge = &flow.edges[seg.edge];
        if edge.line == EdgeLine::Invisible || route.points.len() < 2 {
            continue;
        }
        let (head_lower, head_upper) = if reversed[seg.edge] { (edge.tail, edge.head) } else { (edge.head, edge.tail) };
        let count = route.points.len();
        if seg.last {
            let (a, b) = (route.points[count - 2], route.points[count - 1]);
            put_head(&mut grid, b, ((b.0 - a.0).signum(), (b.1 - a.1).signum()), head_lower);
        }
        if seg.first {
            let (a, b) = (route.points[0], route.points[1]);
            put_head(&mut grid, a, ((a.0 - b.0).signum(), (a.1 - b.1).signum()), head_upper);
        }
    }

    // ---- labels (first segment of each edge); the ones that do not fit go to a footnote
    let mut dropped: Vec<String> = Vec::new();
    for (plan, route) in planned.iter().zip(&routes) {
        let seg = &segs[plan.seg];
        let edge = &flow.edges[seg.edge];
        let Some(label) = edge.label.as_ref().filter(|_| seg.first && edge.line != EdgeLine::Invisible) else { continue };
        let Some(route) = route else { continue };
        let width = UnicodeWidthStr::width(label.as_str());
        let mut spot = None;
        for (x, y) in label_candidates(&route.points, width, horizontal) {
            if grid.span_free(x, y, width) {
                spot = Some((x, y));
                break;
            }
        }
        match spot {
            Some((x, y)) => {
                grid.text(x, y as usize, label, Role::Label);
            }
            None => {
                let (from, to) = (edge.from, edge.to);
                dropped.push(format!("{} → {}: {}", clean_label(&flow.labels[from]).join(" "), clean_label(&flow.labels[to]).join(" "), label));
            }
        }
    }
    let mut result = TextDiagram::from_grid(grid);
    for note in dropped {
        result.push_text_row(&format!("  ({note})"), Role::Muted);
    }
    result
}

fn source_overflow(width: usize) -> TextDiagram {
    let mut grid = Grid::new(width.max(10), 1);
    grid.text(0, 0, "diagram too large for the text view", Role::Muted);
    TextDiagram::from_grid(grid)
}

fn put_head(grid: &mut Grid, at: (i64, i64), direction: (i64, i64), head: EdgeHead) {
    let ch = match head {
        EdgeHead::None => return,
        EdgeHead::Circle => '○',
        EdgeHead::Cross => '×',
        _ => match direction {
            (1, 0) => '▶',
            (-1, 0) => '◀',
            (0, 1) => '▼',
            _ => '▲',
        },
    };
    grid.put(at.0, at.1, ch, Role::Arrow);
}

/// Where an edge label may go, best first, in final grid coordinates.
fn label_candidates(points: &[(i64, i64)], width: usize, horizontal: bool) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    let w = width as i64;
    if points.len() < 2 {
        return out;
    }
    if horizontal {
        let first = (points[0], points[1]);
        let last = (points[points.len() - 2], points[points.len() - 1]);
        for (a, b) in [first, last] {
            // run along x between a and b (first/last runs are horizontal)
            if a.1 != b.1 {
                continue;
            }
            let (lo, hi) = (a.0.min(b.0), a.0.max(b.0));
            for dy in [-1, 1] {
                for x in [lo + 1, hi - w] {
                    out.push((x, a.1 + dy));
                }
                out.push((lo + (hi - lo - w) / 2, a.1 + dy));
            }
        }
    } else {
        let first = points[0];
        let last = points[points.len() - 1];
        let (top, bottom) = (first.1.min(last.1), first.1.max(last.1));
        let stems = [(first.0, first.1, if points.len() > 2 { points[1].1 } else { last.1 }), (last.0, if points.len() > 2 { points[points.len() - 2].1 } else { first.1 }, last.1)];
        let leftwards = last.0 < first.0;
        let mut candidates = Vec::new();
        for (stem, from, to) in stems {
            let (lo, hi) = (from.min(to).max(top), from.max(to).min(bottom));
            for y in lo..=hi {
                candidates.push((true, (stem + 2, y)));
                candidates.push((false, (stem - 1 - w, y)));
            }
        }
        // Labels sit on the side the edge is heading, away from sibling edges.
        candidates.sort_by_key(|(right, _)| *right == leftwards);
        out.extend(candidates.into_iter().map(|(_, spot)| spot));
        if points.len() > 2 {
            let lane = points[1].1;
            let (a, b) = (points[1].0.min(points[2].0), points[1].0.max(points[2].0));
            out.push((a + (b - a - w) / 2, lane));
        }
    }
    out
}

fn draw_node(grid: &mut Grid, x: i64, y: i64, w: usize, h: usize, shape: NodeShape, lines: &[String]) {
    let (w, h) = (w as i64, h as i64);
    let (tl, tr, bl, br, horiz, vert) = match shape {
        NodeShape::Round | NodeShape::Stadium | NodeShape::Circle | NodeShape::DoubleCircle => ('╭', '╮', '╰', '╯', '─', '│'),
        NodeShape::Rhombus | NodeShape::Hexagon => ('╱', '╲', '╲', '╱', '─', '│'),
        NodeShape::Subroutine => ('╔', '╗', '╚', '╝', '═', '║'),
        NodeShape::Cylinder | NodeShape::LinedCylinder => ('╭', '╮', '╰', '╯', '─', '│'),
        NodeShape::Parallelogram | NodeShape::Trapezoid => ('╱', '╱', '╱', '╱', '─', '│'),
        NodeShape::ParallelogramAlt | NodeShape::TrapezoidAlt => ('╲', '╲', '╲', '╲', '─', '│'),
        NodeShape::Asymmetric => ('┌', '┐', '└', '┘', '─', '│'),
        _ => ('┌', '┐', '└', '┘', '─', '│'),
    };
    for col in 0..w {
        let (top, bottom) = match col {
            0 => (tl, bl),
            c if c == w - 1 => (tr, br),
            _ => (horiz, horiz),
        };
        grid.put(x + col, y, top, Role::Border);
        grid.put(x + col, y + h - 1, bottom, Role::Border);
    }
    for row in 1..h - 1 {
        grid.put(x, y + row, vert, Role::Border);
        grid.put(x + w - 1, y + row, vert, Role::Border);
    }
    if matches!(shape, NodeShape::Cylinder | NodeShape::LinedCylinder) && h >= 4 {
        grid.put(x, y + 1, '├', Role::Border);
        grid.put(x + w - 1, y + 1, '┤', Role::Border);
        for col in 1..w - 1 {
            grid.put(x + col, y + 1, '─', Role::Border);
        }
    }
    let first_text_row = if matches!(shape, NodeShape::Cylinder | NodeShape::LinedCylinder) { 2 } else { 1 };
    for (i, line) in lines.iter().enumerate() {
        let width = UnicodeWidthStr::width(line.as_str()) as i64;
        let start = x + (w - width) / 2;
        grid.text(start, (y + first_text_row + i as i64) as usize, line, Role::Text);
    }
}

// ---------------------------------------------------------------- sequence

enum SeqRow {
    Message { from: usize, to: usize, text: String, arrow: ArrowKind },
    Note { position: NotePosition, a: usize, b: usize, lines: Vec<String> },
    Divider(String),
}

fn flatten_sequence(items: &[SequenceItem], ids: &mut Vec<(String, String, bool)>, rows: &mut Vec<SeqRow>, counter: &mut Option<(f64, f64)>) {
    let lookup = |ids: &mut Vec<(String, String, bool)>, id: &str| -> usize {
        match ids.iter().position(|(known, _, _)| known == id) {
            Some(i) => i,
            None => {
                ids.push((id.to_string(), id.to_string(), false));
                ids.len() - 1
            }
        }
    };
    let divider = |rows: &mut Vec<SeqRow>, keyword: &str, label: &str| {
        rows.push(SeqRow::Divider(if label.trim().is_empty() { keyword.to_string() } else { format!("{keyword} [{}]", label.trim()) }));
    };
    for item in items {
        match item {
            SequenceItem::Message(message) => {
                let (from, to) = (lookup(ids, &message.from), lookup(ids, &message.to));
                let mut text = clean_label(&message.text).join(" ");
                if let Some((value, step)) = counter.as_mut() {
                    text = format!("{}. {text}", *value);
                    *value += *step;
                }
                rows.push(SeqRow::Message { from, to, text, arrow: message.arrow });
            }
            SequenceItem::Note(note) => {
                let indexes: Vec<usize> = note.participants.iter().map(|p| lookup(ids, p)).collect();
                let (a, b) = (indexes.iter().copied().min().unwrap_or(0), indexes.iter().copied().max().unwrap_or(0));
                rows.push(SeqRow::Note { position: note.position, a, b, lines: clean_label(&note.text) });
            }
            SequenceItem::Alt(branches) | SequenceItem::Par(branches) | SequenceItem::Critical(branches) => {
                let (first, rest) = match item {
                    SequenceItem::Alt(_) => ("alt", "else"),
                    SequenceItem::Par(_) => ("par", "and"),
                    _ => ("critical", "option"),
                };
                for (i, branch) in branches.iter().enumerate() {
                    divider(rows, if i == 0 { first } else { rest }, &branch.label);
                    flatten_sequence(&branch.items, ids, rows, counter);
                }
            }
            SequenceItem::Loop(block) | SequenceItem::Opt(block) | SequenceItem::Break(block) => {
                let keyword = match item {
                    SequenceItem::Loop(_) => "loop",
                    SequenceItem::Opt(_) => "opt",
                    _ => "break",
                };
                divider(rows, keyword, &block.label);
                flatten_sequence(&block.items, ids, rows, counter);
            }
            SequenceItem::Rect(rect) => flatten_sequence(&rect.items, ids, rows, counter),
            SequenceItem::AutoNumber(config) => *counter = config.map(|config| (config.start, config.step)),
            _ => {}
        }
    }
}

fn render_sequence(diagram: &SequenceDiagram) -> TextDiagram {
    let mut ids: Vec<(String, String, bool)> = diagram.participants.iter().map(|p| (p.id.clone(), if p.display.is_empty() { p.id.clone() } else { p.display.clone() }, matches!(p.kind, mermaid_svg::ast::ParticipantKind::Actor))).collect();
    let mut rows: Vec<SeqRow> = Vec::new();
    let mut counter = None;
    if diagram.autonumber {
        counter = Some((1.0, 1.0));
    }
    flatten_sequence(&diagram.items, &mut ids, &mut rows, &mut counter);
    let count = ids.len().max(1);
    let titles: Vec<String> = ids.iter().map(|(_, display, _)| clean_label(display).join(" ")).collect();
    let header_w: Vec<usize> = titles
        .iter()
        .map(|title| {
            let w = UnicodeWidthStr::width(title.as_str()) + 4;
            if w % 2 == 0 {
                w + 1
            } else {
                w
            }
        })
        .collect();
    // gap[i] = distance between lifeline i and i+1
    let mut gap: Vec<usize> = (0..count.saturating_sub(1)).map(|i| (header_w[i] + header_w[i + 1]) / 2 + 2).collect();
    let mut needs: Vec<(usize, usize, usize)> = Vec::new();
    for row in &rows {
        match row {
            SeqRow::Message { from, to, text, .. } => {
                let width = UnicodeWidthStr::width(text.as_str());
                if from == to {
                    if *from + 1 < count {
                        needs.push((*from, *from + 1, width + 7));
                    }
                } else {
                    needs.push((*from.min(to), *from.max(to), width + 5));
                }
            }
            SeqRow::Note { position, a, b, lines } => {
                let width = lines.iter().map(|line| UnicodeWidthStr::width(line.as_str())).max().unwrap_or(0) + 4;
                match position {
                    NotePosition::Over if a != b => needs.push((*a, *b, width.saturating_sub(2))),
                    NotePosition::RightOf if *b + 1 < count => needs.push((*b, *b + 1, width / 2 + 3)),
                    NotePosition::LeftOf if *a > 0 => needs.push((*a - 1, *a, width / 2 + 3)),
                    _ => {}
                }
            }
            SeqRow::Divider(_) => {}
        }
    }
    needs.sort_by_key(|(a, b, _)| b - a);
    for (a, b, need) in needs {
        let have: usize = gap[a..b].iter().sum();
        if have < need {
            gap[b - 1] += need - have;
        }
    }
    let mut centres = vec![0usize; count];
    let left_margin = header_w[0] / 2 + 1;
    centres[0] = left_margin;
    for i in 1..count {
        centres[i] = centres[i - 1] + gap[i - 1];
    }
    let mut width = centres[count - 1] + header_w[count - 1] / 2 + 2;

    // vertical plan
    let mut y = 3usize;
    let mut placed: Vec<usize> = Vec::with_capacity(rows.len());
    for row in &rows {
        placed.push(y);
        y += match row {
            SeqRow::Message { from, to, .. } => {
                if from == to {
                    4
                } else {
                    3
                }
            }
            SeqRow::Note { lines, .. } => lines.len() + 3,
            SeqRow::Divider(_) => 2,
        };
    }
    let height = y.max(4);
    // notes can stick out of the lifeline area
    for row in &rows {
        if let SeqRow::Note { position, a, b, lines } = row {
            let box_w = lines.iter().map(|line| UnicodeWidthStr::width(line.as_str())).max().unwrap_or(0) + 4;
            let right = match position {
                NotePosition::Over => (centres[*a] + centres[*b]) / 2 + box_w / 2 + 1,
                NotePosition::RightOf => centres[*b] + 2 + box_w,
                _ => centres[*a] + 1,
            };
            width = width.max(right + 1);
        }
        if let SeqRow::Message { from, to, text, .. } = row {
            if from == to {
                width = width.max(centres[*from] + 6 + UnicodeWidthStr::width(text.as_str()) + 1);
            }
        }
    }
    let mut shift = 0i64;
    for row in &rows {
        if let SeqRow::Note { position: NotePosition::LeftOf, a, lines, .. } = row {
            let box_w = lines.iter().map(|line| UnicodeWidthStr::width(line.as_str())).max().unwrap_or(0) as i64 + 4;
            shift = shift.max(box_w + 2 - centres[*a] as i64);
        }
    }
    let shift = shift.max(0) as usize;
    if shift > 0 {
        for c in &mut centres {
            *c += shift;
        }
        width += shift;
    }
    for row in &rows {
        if let SeqRow::Divider(text) = row {
            width = width.max(UnicodeWidthStr::width(text.as_str()) + 8);
        }
    }
    let mut grid = Grid::new(width, height);
    // lifelines
    for &c in &centres {
        for row in 3..height {
            grid.put(c as i64, row as i64, '┆', Role::Muted);
        }
    }
    // headers
    for (i, title) in titles.iter().enumerate() {
        let w = header_w[i] as i64;
        let x = centres[i] as i64 - w / 2;
        let rounded = ids[i].2;
        let (tl, tr, bl, br) = if rounded { ('╭', '╮', '╰', '╯') } else { ('┌', '┐', '└', '┘') };
        for col in 0..w {
            let (top, bottom) = match col {
                0 => (tl, bl),
                c if c == w - 1 => (tr, br),
                _ => ('─', '─'),
            };
            grid.put(x + col, 0, top, Role::Border);
            grid.put(x + col, 2, if col == w / 2 { '┬' } else { bottom }, Role::Border);
        }
        grid.put(x, 1, '│', Role::Border);
        grid.put(x + w - 1, 1, '│', Role::Border);
        grid.text(x + 2, 1, title, Role::Text);
    }
    // rows
    for (row, &y) in rows.iter().zip(&placed) {
        match row {
            SeqRow::Divider(text) => {
                let line = format!("╌╌ {text} ");
                let used = grid.text(0, y, &line, Role::Muted) as i64;
                for x in used..width as i64 {
                    grid.put(x, y as i64, '╌', Role::Muted);
                }
            }
            SeqRow::Note { position, a, b, lines } => {
                let box_w = lines.iter().map(|line| UnicodeWidthStr::width(line.as_str())).max().unwrap_or(0) as i64 + 4;
                let x = match position {
                    NotePosition::Over => (centres[*a] as i64 + centres[*b] as i64) / 2 - box_w / 2,
                    NotePosition::RightOf => centres[*b] as i64 + 2,
                    _ => centres[*a] as i64 - 1 - box_w,
                };
                let h = lines.len() as i64 + 2;
                for col in 0..box_w {
                    let (top, bottom) = match col {
                        0 => ('┌', '└'),
                        c if c == box_w - 1 => ('┐', '┘'),
                        _ => ('─', '─'),
                    };
                    grid.put(x + col, y as i64, top, Role::Border);
                    grid.put(x + col, y as i64 + h - 1, bottom, Role::Border);
                    for r in 1..h - 1 {
                        grid.put(x + col, y as i64 + r, if col == 0 || col == box_w - 1 { '│' } else { ' ' }, Role::Border);
                    }
                }
                for (i, line) in lines.iter().enumerate() {
                    grid.text(x + 2, y + 1 + i, line, Role::Text);
                }
            }
            SeqRow::Message { from, to, text, arrow } => {
                let (cf, ct) = (centres[*from] as i64, centres[*to] as i64);
                let dashed =
                    matches!(arrow, ArrowKind::Dashed | ArrowKind::DashedArrow | ArrowKind::DashedCross | ArrowKind::DashedOpen | ArrowKind::BiDashedArrow | ArrowKind::DashedHalfArrowTop | ArrowKind::DashedHalfArrowBottom | ArrowKind::DashedHalfArrowStartTop | ArrowKind::DashedHalfArrowStartBottom);
                let line = if dashed { '┄' } else { '─' };
                let (head_end, head_start) = match arrow {
                    ArrowKind::Solid | ArrowKind::Dashed => (None, None),
                    ArrowKind::Cross | ArrowKind::DashedCross => (Some('×'), None),
                    ArrowKind::Open | ArrowKind::DashedOpen => (Some('▷'), None),
                    ArrowKind::BiSolidArrow | ArrowKind::BiDashedArrow => (Some('▶'), Some('◀')),
                    ArrowKind::HalfArrowStartTop | ArrowKind::HalfArrowStartBottom | ArrowKind::DashedHalfArrowStartTop | ArrowKind::DashedHalfArrowStartBottom => (None, Some('▶')),
                    _ => (Some('▶'), None),
                };
                if from == to {
                    grid.text(cf + 2, y, text, Role::Label);
                    let ay = y as i64 + 1;
                    grid.put(cf, ay, '├', Role::Edge);
                    grid.put(cf + 1, ay, line, Role::Edge);
                    grid.put(cf + 2, ay, line, Role::Edge);
                    grid.put(cf + 3, ay, '┐', Role::Edge);
                    grid.put(cf, ay + 1, '┤', Role::Edge);
                    grid.put(cf + 1, ay + 1, head_end.map_or(line, |_| '◀'), Role::Arrow);
                    grid.put(cf + 2, ay + 1, line, Role::Edge);
                    grid.put(cf + 3, ay + 1, '┘', Role::Edge);
                    continue;
                }
                let right = ct > cf;
                let (lo, hi) = (cf.min(ct), cf.max(ct));
                let width_text = UnicodeWidthStr::width(text.as_str()) as i64;
                let label_x = (lo + hi) / 2 - width_text / 2;
                grid.text(label_x.max(lo + 2), y, text, Role::Label);
                let ay = y as i64 + 1;
                for x in lo + 1..hi {
                    grid.put(x, ay, line, Role::Edge);
                }
                grid.put(cf, ay, if right { '├' } else { '┤' }, Role::Edge);
                grid.put(ct, ay, if right { '┤' } else { '├' }, Role::Edge);
                let flip = |c: char| {
                    if right {
                        c
                    } else {
                        match c {
                            '▶' => '◀',
                            '◀' => '▶',
                            '▷' => '◁',
                            o => o,
                        }
                    }
                };
                if let Some(head) = head_end {
                    grid.put(if right { ct - 1 } else { ct + 1 }, ay, flip(head), Role::Arrow);
                }
                if let Some(head) = head_start {
                    grid.put(if right { cf + 1 } else { cf - 1 }, ay, flip(head), Role::Arrow);
                }
            }
        }
    }
    TextDiagram::from_grid(grid)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(source: &str, width: usize) -> Vec<String> {
        render(source, width, true).expect("renders").plain()
    }

    fn dump(rows: &[String]) -> String {
        rows.join("\n")
    }

    #[test]
    fn left_to_right_chain_has_boxes_arrows_and_labels() {
        let rows = text("flowchart LR\n  A[Start] -->|go| B(Next)\n  B --> C{Ok?}", 100);
        let all = dump(&rows);
        assert!(all.contains("│ Start │"), "{all}");
        assert!(all.contains("╭──────╮") || all.contains("╭"), "{all}");
        assert!(all.contains("go"), "{all}");
        assert!(all.contains('▶'), "{all}");
        assert!(all.contains("╱") && all.contains("Ok?"), "{all}");
        assert_eq!(rows.len(), 3, "{all}");
        let middle = rows.iter().find(|row| row.contains("Start")).unwrap();
        assert!(middle.contains("─▶") && middle.contains("Next"), "{all}");
    }

    #[test]
    fn top_down_decision_branches() {
        let rows = text("graph TD\n  A[Start] --> B{Ok?}\n  B -->|yes| C[One]\n  B -->|no| D[Two]\n  C --> E[End]\n  D --> E", 100);
        let all = dump(&rows);
        for word in ["Start", "Ok?", "One", "Two", "End", "yes", "no"] {
            assert!(all.contains(word), "{word} missing in\n{all}");
        }
        assert!(all.contains('▼'), "{all}");
        let start = rows.iter().position(|row| row.contains("Start")).unwrap();
        let end = rows.iter().position(|row| row.contains("End")).unwrap();
        assert!(start < end, "{all}");
        let one = rows.iter().position(|row| row.contains("One")).unwrap();
        let two = rows.iter().position(|row| row.contains("Two")).unwrap();
        assert_eq!(one, two, "{all}");
    }

    #[test]
    fn two_way_cycle_is_one_line_with_two_heads() {
        let rows = text("flowchart LR\n  Demo[Demo Note] --> Start[Getting Started]\n  Start --> Demo", 100);
        let all = dump(&rows);
        assert!(all.contains('▶') && all.contains('◀'), "{all}");
        assert_eq!(rows.len(), 3, "{all}");
    }

    #[test]
    fn too_wide_left_to_right_falls_back_to_top_down() {
        let source = "flowchart LR\n  A[Alpha node] --> B[Bravo node] --> C[Charlie node] --> D[Delta node]";
        let wide = render(source, 1000, true).unwrap();
        assert!(wide.width > 60 && wide.height() == 3);
        let fitted = render(source, 40, true).unwrap();
        assert!(!fitted.overflow, "{}", dump(&fitted.plain()));
        assert!(fitted.width <= 40 && fitted.height() > 3);
    }

    #[test]
    fn hopelessly_wide_diagram_overflows_with_a_viewer_hint() {
        let source = "flowchart LR\n  A[x] --> B[y]";
        let inline = render(source, 4, true).unwrap();
        assert!(inline.overflow);
        assert!(inline.plain().last().unwrap().contains("Enter"));
        assert!(!render(source, 4, false).unwrap().plain().last().unwrap().contains("Enter"));
    }

    #[test]
    fn long_edges_route_through_straight_dummy_lanes() {
        let rows = text("graph TD\n  A --> B\n  B --> C\n  A --> C", 100);
        let all = dump(&rows);
        for word in ["A", "B", "C"] {
            assert!(all.contains(word), "{all}");
        }
        assert!(all.matches('▼').count() >= 3, "{all}");
    }

    #[test]
    fn sequence_diagram_has_lifelines_and_arrows() {
        let rows = text("sequenceDiagram\n  Alice->>Bob: Hello\n  Bob-->>Alice: Hi back", 100);
        let all = dump(&rows);
        assert!(all.contains("Alice") && all.contains("Bob") && all.contains("Hello") && all.contains("Hi back"), "{all}");
        assert!(all.contains('▶') && all.contains('◀') && all.contains('┆') && all.contains('┄'), "{all}");
    }

    #[test]
    fn unsupported_kinds_and_parse_errors_are_reported() {
        assert_eq!(render("pie\n  \"a\": 1", 80, true).unwrap_err(), TextError::Unsupported);
        assert!(matches!(render("flowchart LR\n  A[oops --> B", 80, true), Err(TextError::Parse(_))));
        assert!(source_listing("pie\n  \"a\": 1").plain()[0] == "pie");
    }

    #[test]
    fn dump_for_eyes() {
        let cases = [
            "flowchart LR\n  A[User] -->|request| B(Server)\n  B --> C{Valid?}\n  C -->|yes| D[(Database)]\n  C -->|no| E[Error page]",
            "flowchart TD\n  A[Start] --> B{Is it working?}\n  B -->|Yes| C[Great!]\n  B -->|No| D[Debug]\n  D --> B\n  C --> E[Ship it]",
            "graph BT\n  A --> B\n  A --> C\n  B --> D\n  C --> D\n  A --> D",
            "flowchart RL\n  A[One] --> B[Two] -.-> C[Three] ==> D[Four]",
            "sequenceDiagram\n  autonumber\n  participant A as Alice\n  actor B as Bob\n  A->>B: Hello Bob, how are you?\n  Note over A,B: A typical interaction\n  B-->>A: Great!\n  B->>B: think\n  loop every minute\n    A-)B: ping\n  end",
        ];
        for case in cases {
            let rows = text(case, 90);
            println!("{}\n", rows.join("\n"));
        }
    }
}
