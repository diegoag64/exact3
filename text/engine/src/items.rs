use exact_layout::{Direction, LayoutUnit, NodeKey, TextStyle, UnicodeBidi, VerticalAlign};
use std::{cell::OnceCell, ops::Range};
#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    Text,
    InlineBoxStart {
        node: NodeKey,
        direction: Direction,
        continuation: bool,
        padding_start: LayoutUnit,
        border_start: LayoutUnit,
        margin_start: LayoutUnit,
        vertical_align: VerticalAlign,
        /// No padding, border or margin on any side and not positioned:
        /// the box's rectangles are those of its contents.
        paint_only: bool,
    },
    InlineBoxEnd {
        node: NodeKey,
        padding_end: LayoutUnit,
        border_end: LayoutUnit,
        margin_end: LayoutUnit,
    },
    EmptyInline {
        decorated: bool,
    },
    AtomicInline {
        node: NodeKey,
        width: LayoutUnit,
        height: LayoutUnit,
        baseline: LayoutUnit,
        vertical_align: VerticalAlign,
    },
    ForcedBreak,
    Tab,
    SoftHyphen,
    BidiControl(char),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: ItemKind,
    pub bytes: Range<usize>,
    pub source: Range<usize>,
    pub style: usize,
}
#[derive(Clone, Debug, Default)]
pub struct Items {
    text: String,
    items: Vec<Item>,
    utf16: OnceCell<Vec<(usize, usize)>>,
    /// The open inline boxes and whether each, or a box around it, has an
    /// edge: an empty box's paint position is derived here, so every path
    /// that builds items (the collector, an edit's window) makes the same.
    open: Vec<(NodeKey, bool)>,
}
impl Items {
    pub fn plain(text: &str) -> Self {
        let mut items = Self::default();
        items.push_text(text, 0, 0);
        items
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn items(&self) -> &[Item] {
        &self.items
    }
    pub fn utf16_offset(&self, byte: usize) -> Option<usize> {
        let map = self.utf16.get_or_init(|| {
            let mut utf16 = 0;
            let mut map: Vec<_> = self
                .text
                .char_indices()
                .map(|(i, ch)| {
                    let entry = (i, utf16);
                    utf16 += ch.len_utf16();
                    entry
                })
                .collect();
            map.push((self.text.len(), utf16));
            map
        });
        map.binary_search_by_key(&byte, |p| p.0)
            .ok()
            .map(|i| map[i].1)
    }
    pub fn push_text(&mut self, s: &str, source: usize, style: usize) {
        let mut run = 0;
        for (i, ch) in s.char_indices() {
            let kind = match ch {
                '\r' | '\n' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                    ItemKind::ForcedBreak
                }
                '\t' => ItemKind::Tab,
                '\u{ad}' => ItemKind::SoftHyphen,
                '\u{202a}'..='\u{202e}'
                | '\u{2066}'..='\u{2069}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{61c}' => ItemKind::BidiControl(ch),
                _ => continue,
            };
            if i > run {
                self.append(ItemKind::Text, &s[run..i], source + run..source + i, style)
            }
            run = i + ch.len_utf8();
            self.append(kind, &s[i..run], source + i..source + run, style);
        }
        if run < s.len() {
            self.append(
                ItemKind::Text,
                &s[run..],
                source + run..source + s.len(),
                style,
            )
        }
    }
    pub fn push(&mut self, kind: ItemKind, source: Range<usize>, style: usize) {
        match kind {
            ItemKind::InlineBoxStart {
                node, paint_only, ..
            } => {
                let outer = self.open.last().is_some_and(|o| o.1);
                self.open.push((node, outer || !paint_only));
            }
            ItemKind::InlineBoxEnd { node, .. } => {
                let decorated = self
                    .open
                    .iter()
                    .rposition(|o| o.0 == node)
                    .map(|i| self.open.drain(i..).next().unwrap().1);
                let empty = matches!(
                    self.items.last(),
                    Some(Item { kind: ItemKind::InlineBoxStart { node: start, .. }, .. }) if *start == node
                );
                if let (true, Some(decorated)) = (empty, decorated) {
                    self.push(
                        ItemKind::EmptyInline { decorated },
                        source.start..source.start,
                        style,
                    );
                }
            }
            _ => (),
        }
        let mut buf = [0; 4];
        let s = match kind {
            ItemKind::AtomicInline { .. } => "\u{fffc}",
            // A paint position that is no character of the paragraph: a
            // word joiner is removed by the bidi algorithm (UAX #9 X9), is
            // not white space and has no script; line breaking projects it
            // out.
            ItemKind::EmptyInline { .. } => "\u{2060}",
            ItemKind::ForcedBreak => "\u{2028}",
            ItemKind::Tab => "\t",
            ItemKind::SoftHyphen => "\u{ad}",
            ItemKind::BidiControl(c) => c.encode_utf8(&mut buf),
            ItemKind::InlineBoxStart { .. } | ItemKind::InlineBoxEnd { .. } => "",
            ItemKind::Text => panic!("use push_text for text"),
        };
        self.append(kind, s, source, style)
    }
    /// Appends the controls surrounding a styled inline. Each virtual scalar maps
    /// to the insertion point at its opening or closing source edge.
    pub fn push_bidi_edge(
        &mut self,
        mode: UnicodeBidi,
        direction: Direction,
        opening: bool,
        source: usize,
        style: usize,
    ) {
        let (open, close) = crate::bidi::controls(mode, direction);
        for ch in (if opening { open } else { close }).chars() {
            self.push(ItemKind::BidiControl(ch), source..source, style)
        }
    }
    fn append(&mut self, kind: ItemKind, s: &str, source: Range<usize>, style: usize) {
        self.utf16.take();
        let start = self.text.len();
        self.text.push_str(s);
        self.items.push(Item {
            kind,
            bytes: start..self.text.len(),
            source,
            style,
        })
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub byte: usize,
    pub source: Range<usize>,
    pub ch: char,
    pub style: usize,
    pub kind: ItemKind,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flow {
    pub text: String,
    pub cells: Vec<Cell>,
    pub edges: Vec<Item>,
    pub(crate) has_empty_inline: bool,
    indices: Vec<u32>,
}
impl Flow {
    pub(crate) fn push_cell(&mut self, mut c: Cell) {
        self.has_empty_inline |= matches!(c.kind, ItemKind::EmptyInline { .. });
        c.byte = self.text.len();
        let i = u32::try_from(self.cells.len()).expect("paragraph exceeds cluster index range");
        self.indices.push(i);
        self.indices
            .extend(std::iter::repeat_n(i + 1, c.ch.len_utf8() - 1));
        self.text.push(c.ch);
        self.cells.push(c);
    }
    pub fn styles_valid(&self, styles: &[TextStyle]) -> bool {
        self.cells.iter().all(|c| c.style < styles.len())
    }
    pub fn index(&self, byte: usize) -> usize {
        self.indices
            .get(byte)
            .map_or(self.cells.len(), |&i| i as usize)
    }
    pub fn byte(&self, i: usize) -> usize {
        self.cells.get(i).map_or(self.text.len(), |c| c.byte)
    }
}
