use crate::property::{Kind, Property, Size};
use exact_layout::{
    AlignSelf, BoxStyle, Direction, Display, GridAlignment, Overflow, Position, TextStyle,
    UnicodeBidi,
};
use std::fmt::Write;

pub const VIEWPORT: [u16; 2] = [800, 600];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub(crate) reduction_id: usize,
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

    /// The box's computed style. Every authored box is a `div`; the values the
    /// browser computes for an unstyled `div` and the engine's defaults leave
    /// otherwise are set here (the browser check of an unstyled box compares
    /// every row).
    pub fn computed(&self, direction: Direction, inherited: &TextStyle) -> (BoxStyle, TextStyle) {
        let mut style = BoxStyle {
            display: Display::Block,
            ..BoxStyle::default()
        };
        style.writing.direction = direction;
        // `align-items` and `justify-items` compute to `normal` initially.
        style.grid_container.align_items = GridAlignment::Standard(AlignSelf::Normal);
        style.grid_container.justify_items = GridAlignment::Standard(AlignSelf::Normal);
        let mut text = inherited.clone();
        // The user-agent style sheet gives a `div` `unicode-bidi: isolate`; the
        // property is not inherited.
        text.unicode_bidi = UnicodeBidi::Isolate;
        for property in &self.properties {
            property.apply(&mut style, &mut text);
        }
        (style, text)
    }

    pub fn display(&self) -> Display {
        match self.get(Kind::Display) {
            Some(Property::Display(display)) => *display,
            _ => Display::Block,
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
        output.push_str("<div");
        if let Some(index) = index {
            write!(output, " data-box=\"{index}\"").unwrap();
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
        for ch in self.text.chars() {
            match ch {
                '&' => output.push_str("&amp;"),
                '<' => output.push_str("&lt;"),
                '>' => output.push_str("&gt;"),
                _ => output.push(ch),
            }
        }
        for child in &self.children {
            child.write_html(output, index);
        }
        output.push_str("</div>");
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
