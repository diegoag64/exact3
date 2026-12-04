use exact_game_data::{Field, Reader, Record, Shape, Writer};

fn duplicate() -> Shape {
    let field = Field {
        tag: 7,
        name: "",
        shape: Shape::U8,
        default: None,
    };
    Shape::Record(Record {
        id: 1,
        name: "",
        fields: vec![field.clone(), field],
        retired: exact_game_data::Retired::default(),
    })
}
#[test]
fn duplicate_tags_are_refused_at_every_depth() {
    for shape in [
        duplicate(),
        Shape::Option(Box::new(duplicate())),
        Shape::Seq(Box::new(duplicate()), exact_game_data::Cap::NONE),
    ] {
        let mut w = Writer::new();
        shape.encode(&mut w);
        assert!(Shape::decode(&mut Reader::new(w.as_bytes())).is_err());
    }
}
