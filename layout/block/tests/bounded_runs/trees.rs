use exact_layout::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tree {
    List,
    Grid,
    Paragraph,
    Word,
    LongParagraph,
    LongWord,
    MixedWord,
    StyledWords,
    DenseGrid,
    BalancedBreakAll,
    Removal,
    Release,
    NarrowParagraph,
    NarrowParagraphTwice,
    NarrowParagraphFiveTimes,
}
impl Tree {
    /// The first thirteen trees: those the core's layout driver is read on, and those
    /// each job is driven whole on.
    pub(super) const SEAM: usize = 13;
    pub(super) const ALL: [Tree; 15] = [
        Tree::List,
        Tree::Grid,
        Tree::Paragraph,
        Tree::Word,
        Tree::DenseGrid,
        Tree::BalancedBreakAll,
        Tree::Removal,
        Tree::Release,
        Tree::LongParagraph,
        Tree::LongWord,
        Tree::MixedWord,
        Tree::StyledWords,
        Tree::NarrowParagraph,
        Tree::NarrowParagraphTwice,
        Tree::NarrowParagraphFiveTimes,
    ];
    pub(super) fn name(self) -> &'static str {
        match self {
            Tree::List => "list",
            Tree::Grid => "grid",
            Tree::Paragraph => "paragraph",
            Tree::Word => "word",
            Tree::LongParagraph => "long-paragraph",
            Tree::LongWord => "long-word",
            Tree::MixedWord => "mixed-word",
            Tree::StyledWords => "styled-words",
            Tree::DenseGrid => "dense-grid",
            Tree::BalancedBreakAll => "balanced-break-all",
            Tree::Removal => "removal",
            Tree::Release => "release",
            Tree::NarrowParagraph => "narrow-paragraph",
            Tree::NarrowParagraphTwice => "narrow-paragraph-400000",
            Tree::NarrowParagraphFiveTimes => "narrow-paragraph-1000000",
        }
    }
}

pub(super) fn block() -> BoxStyle {
    BoxStyle {
        display: Display::Block,
        ..Default::default()
    }
}
fn flex(direction: FlexDirection) -> BoxStyle {
    BoxStyle {
        display: Display::Flex,
        flex_direction: direction,
        ..Default::default()
    }
}
fn text(t: &mut SimpleTree, parent: NodeKey, words: String) {
    let node = t.insert(Some(parent), block());
    t.set_text(node, words);
}

/// 20,000 words, 108,887 characters.
fn paragraph() -> String {
    let words = [
        "layout",
        "is",
        "a",
        "constraint",
        "space",
        "in",
        "and",
        "fragment",
        "out",
    ];
    let body: Vec<&str> = words.iter().cycle().take(20_000).copied().collect();
    body.join(" ")
}

/// A root of `solver` over `children` boxes of a fixed size: the frame a cancelled
/// layout leaves holding as many fragments as it had placed.
#[allow(dead_code)]
pub(super) fn wide(solver: Solver, children: usize) -> (SimpleTree, NodeKey, Solver) {
    let mut t = SimpleTree::default();
    let root = match solver {
        Solver::Flex => flex(FlexDirection::Column),
        Solver::Grid => BoxStyle {
            display: Display::Grid,
            grid: GridStyle {
                columns: vec![GridTrackSize::Fr(1.); 20],
                rows: vec![],
            },
            ..Default::default()
        },
        _ => block(),
    };
    let root = t.insert(None, root);
    for _ in 0..children {
        let child = BoxStyle {
            size: [LengthValue::Px(3.), LengthValue::Px(4.)],
            ..block()
        };
        t.insert(Some(root), child);
    }
    (t, root, solver)
}

/// The three trees of LLP 1177.018 §5 and the adversarial set of LLP 1186 §3.3, with the
/// solver its root is asked through.
pub(super) fn build(tree: Tree) -> (SimpleTree, NodeKey, Solver) {
    let mut t = SimpleTree::default();
    match tree {
        // 2,000 rows of five boxes: a row, an icon, a column, a title and a body.
        // `Release` is the same list, its second layout cancelled.
        Tree::List | Tree::Release => {
            let root = t.insert(None, flex(FlexDirection::Column));
            for i in 0..2000 {
                let row = BoxStyle {
                    gap: [LengthValue::Px(12.); 2],
                    padding: [LengthValue::Px(16.); 4],
                    ..flex(FlexDirection::Row)
                };
                let row = t.insert(Some(root), row);
                let icon = BoxStyle {
                    size: [LengthValue::Px(28.), LengthValue::Px(24.)],
                    ..block()
                };
                t.insert(Some(row), icon);
                let column = BoxStyle {
                    flex_grow: 1.,
                    gap: [LengthValue::Px(4.); 2],
                    ..flex(FlexDirection::Column)
                };
                let column = t.insert(Some(row), column);
                text(&mut t, column, format!("Title {i}"));
                let body = "A body that wraps onto a second line at a phone's width";
                text(&mut t, column, body.into());
            }
            (t, root, Solver::Flex)
        }
        // 100 rows of 20 cells of five boxes: a cell, a column, a text, a row, a text.
        Tree::Grid => {
            let root = BoxStyle {
                display: Display::Grid,
                grid: GridStyle {
                    columns: vec![GridTrackSize::Fr(1.); 20],
                    rows: vec![],
                },
                gap: [LengthValue::Px(4.); 2],
                ..Default::default()
            };
            let root = t.insert(None, root);
            for i in 0..2000 {
                let cell = t.insert(Some(root), block());
                let column = t.insert(Some(cell), flex(FlexDirection::Column));
                text(&mut t, column, format!("Cell {i}"));
                let row = t.insert(Some(column), flex(FlexDirection::Row));
                text(&mut t, row, "note".into());
            }
            (t, root, Solver::Grid)
        }
        Tree::Paragraph => {
            let root = t.insert(None, flex(FlexDirection::Column));
            text(&mut t, root, paragraph());
            (t, root, Solver::Flex)
        }
        // 200,000 characters of two-letter words in a column narrower than one of
        // them: a word a line, 66,667 lines; and the same at 400,000 and at 1,000,000
        // characters, where a table as long as the paragraph is two and five times the
        // size.
        Tree::NarrowParagraph | Tree::NarrowParagraphTwice | Tree::NarrowParagraphFiveTimes => {
            let words = match tree {
                Tree::NarrowParagraph => 66_667,
                Tree::NarrowParagraphTwice => 133_334,
                _ => 333_334,
            };
            let root = t.insert(None, flex(FlexDirection::Column));
            let column = BoxStyle {
                size: [LengthValue::Px(10.), LengthValue::Auto],
                ..block()
            };
            let column = t.insert(Some(root), column);
            text(&mut t, column, "of ".repeat(words));
            (t, root, Solver::Flex)
        }
        Tree::LongParagraph => {
            let root = t.insert(None, flex(FlexDirection::Column));
            text(&mut t, root, "word ".repeat(40_000));
            (t, root, Solver::Flex)
        }
        Tree::StyledWords => {
            let root = t.insert(None, block());
            for i in 0..10_000 {
                let child = t.insert(
                    Some(root),
                    BoxStyle {
                        display: Display::Inline,
                        ..block()
                    },
                );
                t.set_text(child, "word ".into());
                if i % 2 == 1 {
                    let mut style = TextStyle::default();
                    style.font.weight = 700;
                    t.set_text_style(child, style);
                }
            }
            (t, root, Solver::Block)
        }
        Tree::MixedWord | Tree::LongWord | Tree::Word => {
            let root = t.insert(None, block());
            t.set_text(
                root,
                match tree {
                    Tree::MixedWord => "aא".repeat(25_000),
                    Tree::LongWord => "x".repeat(150_000),
                    _ => "x".repeat(50_000),
                },
            );
            (t, root, Solver::Block)
        }
        // Spans of one to seven columns leave holes that dense packing searches again.
        Tree::DenseGrid => {
            let root = BoxStyle {
                display: Display::Grid,
                grid: GridStyle {
                    columns: vec![GridTrackSize::Length(LengthValue::Px(5.)); 100],
                    rows: vec![],
                },
                grid_container: GridContainerStyle {
                    auto_flow: GridAutoFlow {
                        axis: GridFlowAxis::Row,
                        packing: GridPacking::Dense,
                    },
                    ..Default::default()
                },
                ..Default::default()
            };
            let root = t.insert(None, root);
            for i in 0..2000u32 {
                let mut item = BoxStyle {
                    size: [LengthValue::Auto, LengthValue::Px(2.)],
                    ..block()
                };
                item.grid_item.placement[0] = [GridLine::Auto, GridLine::Span(i * 37 % 7 + 1)];
                t.insert(Some(root), item);
            }
            (t, root, Solver::Grid)
        }
        // Six lines of 24 characters at 390 px, a break opportunity after each.
        Tree::BalancedBreakAll => {
            let root = t.insert(None, block());
            let style = TextStyle {
                text_wrap: TextWrap::Balance,
                word_break: WordBreak::BreakAll,
                ..Default::default()
            };
            t.set_text_style(root, style);
            t.set_text(root, "balance".repeat(20));
            (t, root, Solver::Balance)
        }
        Tree::Removal => {
            let root = t.insert(None, block());
            for _ in 0..10_000 {
                let child = BoxStyle {
                    size: [LengthValue::Px(3.), LengthValue::Px(4.)],
                    ..block()
                };
                t.insert(Some(root), child);
            }
            (t, root, Solver::Block)
        }
    }
}
