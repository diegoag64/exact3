use exact_game_data::{Data, DecodeError, Reader, Shape, Writer};
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Padded(pub u8, pub u64);
impl Data for Padded {
    fn encode(&self, w: &mut Writer) {
        self.0.encode(w);
        self.1.encode(w);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Self(u8::decode(r)?, u64::decode(r)?))
    }
    fn shape() -> Shape {
        Shape::Record(exact_game_data::Record {
            id: 321,
            name: "Padded",
            fields: vec![
                exact_game_data::Field {
                    tag: 0,
                    name: "small",
                    shape: u8::shape(),
                    default: None,
                },
                exact_game_data::Field {
                    tag: 1,
                    name: "large",
                    shape: u64::shape(),
                    default: None,
                },
            ],
            retired: exact_game_data::Retired::default(),
        })
    }
}
