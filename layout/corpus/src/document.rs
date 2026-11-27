use crate::property::{Kind, Property, Size};
use exact_layout::{
    AlignSelf, BoxStyle, Direction, Display, GridAlignment, LeafSizing, Overflow, Position,
    TextStyle, UnicodeBidi, VerticalAlign,
};
use std::{fmt::Write, num::NonZeroU16};

pub const VIEWPORT: [u16; 2] = [800, 600];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Element {
    #[default]
    Div,
    Span,
    Image([NonZeroU16; 2]),
}

impl Element {
    pub fn image(width: u16, height: u16) -> Self {
        Self::Image(
            [width, height].map(|n| NonZeroU16::new(n).expect("image dimensions are positive")),
        )
    }

    pub fn pixels(self) -> Option<[u16; 2]> {
        match self {
            Self::Image(size) => Some(size.map(NonZeroU16::get)),
            _ => None,
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::Div => "div",
            Self::Span => "span",
            Self::Image(_) => "img",
        }
    }

    fn display(self) -> Display {
        match self {
            Self::Div => Display::Block,
            Self::Span | Self::Image(_) => Display::Inline,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub(crate) reduction_id: usize,
    pub element: Element,
    pub properties: Vec<Property>,
    pub text: String,
    pub children: Vec<Node>,
}

impl Node {
    pub fn with(mut self, property: Property) -> Self {
        self.set(property);
        self
    }

    pub fn set(&mut self, property: Property) {
        match self
            .properties
            .binary_search_by_key(&property.kind(), Property::kind)
        {
            Ok(i) => self.properties[i] = property,
            Err(i) => self.properties.insert(i, property),
        }
    }

    pub fn get(&self, kind: Kind) -> Option<&Property> {
        self.properties
            .iter()
            .find(|property| property.kind() == kind)
    }

    /// Computed defaults from the element, followed by the declared rows. A
    /// flex or grid item, a float and an absolutely positioned box are
    /// blockified (CSS Display 3 §2.7), as the browser computes them.
    pub fn computed(
        &self,
        direction: Direction,
        inherited: &TextStyle,
        parent: Display,
    ) -> (BoxStyle, TextStyle) {
        let mut style = BoxStyle {
            display: self.element.display(),
            ..BoxStyle::default()
        };
        style.writing.direction = direction;
        // `align-items` and `justify-items` compute to `normal` initially.
        style.grid_container.align_items = GridAlignment::Standard(AlignSelf::Normal);
        style.grid_container.justify_items = GridAlignment::Standard(AlignSelf::Normal);
        let mut text = inherited.clone();
        // The user-agent style sheet gives a `div` `unicode-bidi: isolate`; the
        // property is not inherited.
        text.unicode_bidi = match self.element {
            Element::Div => UnicodeBidi::Isolate,
            Element::Span | Element::Image(_) => UnicodeBidi::Normal,
        };
        text.vertical_align = VerticalAlign::Baseline;
        if self.element.pixels().is_some() {
            // The user-agent style sheet clips a replaced element's overflow.
            style.overflow = [Overflow::Clip; 2];
        }
        for property in &self.properties {
            property.apply(&mut style, &mut text);
        }
        if self.element.pixels().is_some() {
            // The host's natural ratio applies only where no preferred ratio
            // is authored (CSS Sizing 4 §5: `aspect-ratio: w / h` replaces
            // the natural one), as the parity adapter posts it.
            style.leaf_sizing = LeafSizing::Replaced {
                ratio_from_host: self.get(Kind::AspectRatio).is_none(),
            };
        }
        let item = matches!(
            parent,
            Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid
        );
        if item
            || style.float != exact_layout::FloatSide::None
            || matches!(style.position, Position::Absolute | Position::Fixed)
        {
            style.display = match style.display {
                Display::Inline | Display::InlineBlock => Display::Block,
                Display::InlineFlex => Display::Flex,
                Display::InlineGrid => Display::Grid,
                other => other,
            };
        }
        style.overflow = Overflow::computed_pair(style.overflow);
        (style, text)
    }

    pub fn display(&self) -> Display {
        match self.get(Kind::Display) {
            Some(Property::Display(display)) => *display,
            _ => self.element.display(),
        }
    }

    pub fn count(&self) -> usize {
        1 + self.children.iter().map(Self::count).sum::<usize>()
    }

    pub fn html(&self) -> String {
        let mut html = String::new();
        let mut index = Some(0);
        self.write_html(&mut html, &mut index);
        html
    }

    pub fn browser_html(&self) -> String {
        let shell = viewport();
        let mut html = String::new();
        shell.open(&mut html, None);
        self.write_html(&mut html, &mut Some(0));
        html.push_str("</div>");
        html
    }

    fn open(&self, output: &mut String, index: Option<usize>) {
        write!(output, "<{}", self.element.tag()).unwrap();
        if let Some(index) = index {
            write!(output, " data-box=\"{index}\"").unwrap();
        }
        if let Some([width, height]) = self.element.pixels() {
            write!(output, " data-natural=\"{width}x{height}\" src=\"data:image/svg+xml,%3Csvg%20xmlns=%27http://www.w3.org/2000/svg%27%20width=%27{width}%27%20height=%27{height}%27/%3E\"").unwrap();
        }
        if !self.properties.is_empty() {
            output.push_str(" style=\"");
            for (i, property) in self.properties.iter().enumerate() {
                let (name, value) = property.declaration();
                if i != 0 {
                    output.push(';');
                }
                write!(output, "{name}:{value}").unwrap();
            }
            output.push('"');
        }
        output.push('>');
    }

    fn write_html(&self, output: &mut String, index: &mut Option<usize>) {
        self.open(output, *index);
        if let Some(index) = index {
            *index += 1;
        }
        if self.element.pixels().is_some() {
            assert!(
                self.text.is_empty() && self.children.is_empty(),
                "an image is a leaf"
            );
            return;
        }
        for ch in self.text.chars() {
            match ch {
                '&' => output.push_str("&amp;"),
                '<' => output.push_str("&lt;"),
                '\n' => output.push_str("&#10;"),
                '\t' => output.push_str("&#9;"),
                '>' => output.push_str("&gt;"),
                _ => output.push(ch),
            }
        }
        for child in &self.children {
            child.write_html(output, index);
        }
        write!(output, "</{}>", self.element.tag()).unwrap();
    }
}

pub fn viewport() -> Node {
    Node::default()
        .with(Property::Width(Size::Px(VIEWPORT[0])))
        .with(Property::Height(Size::Px(VIEWPORT[1])))
        .with(Property::Position(Position::Relative))
        .with(Property::Overflow(Overflow::Hidden))
}

#[cfg(test)]
pub fn control_document() -> Node {
    use crate::property::{Border, Extent, Length};
    let mut root = Node::default()
        .with(Property::Width(Size::Px(120)))
        .with(Property::MarginLeft(Length::Px(7)))
        .with(Property::Position(Position::Relative))
        .with(Property::Top(Length::Units(17)))
        .with(Property::BorderRight(Border(3)))
        .with(Property::BorderLeft(Border(2)))
        .with(Property::PaddingLeft(Extent::Px(4)))
        .with(Property::PaddingRight(Extent::Px(6)))
        .with(Property::Overflow(Overflow::Hidden));
    root.children.push(
        Node::default()
            .with(Property::Width(Size::Units(6465)))
            .with(Property::Height(Size::Px(13)))
            .with(Property::MarginTop(Length::Px(2))),
    );
    root.children
        .push(Node::default().with(Property::Display(Display::None)));
    root.children
        .push(Node::default().with(Property::Height(Size::Px(0))));
    root
}
