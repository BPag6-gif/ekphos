use super::char_display_width;

/// What a cached set of wrapped heights was measured against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrapKey {
    pub revision: u64,
    pub width: usize,
    pub tab_width: u16,
    pub lines: usize,
}

/// Wrapped height (screen rows) of every logical line at one content width, kept until the buffer, the
/// width or the tab width changes. Scrolling, hit-testing and the scrollbar read it instead of re-walking
/// the text; it is rebuilt at most once per edit or resize, never per frame.
#[derive(Debug, Default)]
pub struct WrapCache {
    key: Option<WrapKey>,
    heights: Vec<u32>,
    /// `prefix[row]` = rows of lines `0..row`; one entry longer than `heights`.
    prefix: Vec<usize>,
}

impl WrapCache {
    pub fn is_current(&self, key: WrapKey) -> bool {
        self.key == Some(key)
    }

    pub fn rebuild<'a>(&mut self, key: WrapKey, lines: impl Iterator<Item = &'a str>) {
        self.heights.clear();
        self.prefix.clear();
        self.prefix.push(0);
        let mut total = 0usize;
        for line in lines {
            let height = wrapped_height(line, key.width, key.tab_width);
            self.heights.push(height as u32);
            total += height;
            self.prefix.push(total);
        }
        self.key = Some(key);
    }

    pub fn height(&self, row: usize) -> usize {
        self.heights.get(row).map_or(1, |&height| height as usize)
    }

    /// Rows of lines `0..row` (folds not subtracted).
    pub fn rows_before(&self, row: usize) -> usize {
        self.prefix.get(row).copied().unwrap_or_else(|| self.prefix.last().copied().unwrap_or(0))
    }
}

/// Screen rows `line` occupies at `content_width` cells, wrapping exactly as the renderer does (a wide
/// character may overshoot the edge; a space that would start a continuation row is dropped).
pub fn wrapped_height(line: &str, content_width: usize, tab_width: u16) -> usize {
    if line.is_empty() || content_width == 0 {
        return 1;
    }
    // Every character is at least one byte and at most as wide as it is long, except tabs.
    if line.len() <= content_width && !line.contains('\t') {
        return 1;
    }
    let mut chars = line.chars().peekable();
    let mut rows = 1;
    while chars.peek().is_some() {
        let mut x: usize = 0;
        if rows > 1 && chars.next_if_eq(&' ').is_some() && chars.peek().is_none() {
            break;
        }
        while chars.peek().is_some() && x < content_width {
            let ch = chars.next().expect("peeked above");
            x += char_display_width(ch, tab_width) as usize;
        }
        if chars.peek().is_some() {
            rows += 1;
        }
    }
    rows
}
