use exact_scene_focus::{Child, Key, Node, Position, Query, Scope, Snapshot, Target};

#[path = "action.rs"]
mod action;
#[path = "form_slot.rs"]
mod composer;

struct Form {
    index: i64,
    field_disabled: bool,
}

impl Snapshot for Form {
    fn scope(&self) -> Option<Scope> {
        Some(Scope { root: 1, ranks: u32::from(self.index > 0) })
    }

    fn node(&self, key: Key) -> Option<Node> {
        let child = |slot| Node {
            position: Some(Position { parent: 1, slot }),
            focusable: true,
            ..Node::default()
        };
        match key {
            1 => Some(Node { children: 2, ..Node::default() }),
            2 => Some(child(0)),
            3 => Some(Node {
                editable: true,
                disabled: self.field_disabled,
                tab_index: self.index,
                ..child(1)
            }),
            _ => None,
        }
    }

    fn child(&self, position: Position) -> Option<Child> {
        (position.parent == 1 && position.slot < 2)
            .then(|| Child::Mounted(2 + u64::from(position.slot)))
    }

    fn ranked(&self, _: Scope, slot: u32) -> Option<Key> {
        (slot == 0 && self.index > 0).then_some(3)
    }

    fn rank_position(&self, _: Scope, key: Key) -> Option<u32> {
        (key == 3 && self.index > 0).then_some(0)
    }
    fn member(&self, _: Key, _: u32) -> Option<Key> {
        None
    }

    fn member_position(&self, _: Key, _: Key) -> Option<u32> {
        None
    }

    fn removed_position(&self, _: Key) -> Option<Position> {
        None
    }
}

pub fn focus(action: &str) -> Option<Key> {
    let query = match action {
        "next" => Query::Next(2),
        "previous" => Query::Previous(2),
        "field" => Query::NextField(2),
        "last" => Query::Last,
        _ => Query::First,
    };
    let form =
        Form { index: if action == "field" { 0 } else { 3 }, field_disabled: action == "disable" };
    match composer::focus(&form, query, |target| target != Target::Mounted(3) || action != "refuse")
        .unwrap()
    {
        Some(Target::Mounted(key)) => Some(key),
        Some(Target::Realize(address)) => panic!("unexpected realization {address:?}"),
        None => None,
    }
}

fn main() {
    let action = std::env::args().nth(1).unwrap_or_default();
    println!("{}", action::pressed() + focus(&action).unwrap_or(0));
}
