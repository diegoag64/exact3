// Generated from the module shape declarations.
use exact_js_bridge::bindings as seam;
use seam::Binding;
#[allow(non_snake_case, non_camel_case_types)]
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub text: String,
    pub due: Option<String>,
}
impl seam::Binding for Note {
    fn shape() -> seam::Shape {
        seam::Shape::Record(vec![
            ("text".into(), <String>::shape()),
            ("due".into(), <Option<String>>::shape()),
        ])
    }
    fn into_plan(self) -> Result<seam::Value, seam::Refusal> {
        Ok(seam::Value::record(vec![
            self.text.into_plan()?,
            self.due.into_plan()?,
        ]))
    }
    fn from_plan(value: &seam::Value) -> Result<Self, seam::Refusal> {
        let seam::Value::Record(fields) = value else {
            return Err(seam::mismatch("Note"));
        };
        if fields.len() != 2 {
            return Err(seam::mismatch("Note"));
        }
        Ok(Self {
            text: <String>::from_plan(&fields[0])?,
            due: <Option<String>>::from_plan(&fields[1])?,
        })
    }
}
#[allow(non_snake_case)]
pub mod exports {
    use super::*;
    pub fn persist(
        realm: &mut seam::Realm,
        host: &mut dyn seam::Host,
        arg_text: String,
    ) -> seam::TypedCall<f64> {
        let arg_text = match arg_text.into_plan() {
            Ok(v) => v,
            Err(e) => return seam::TypedCall::Settled(Err(e.into())),
        };
        seam::call(realm, "persist", &[arg_text], &[<String>::shape()], host)
    }
}
#[allow(non_snake_case)]
pub mod store {
    use super::*;
    pub mod save {
        use super::*;
        pub const OPERATION: u32 = 1;
        pub struct Arguments {
            pub rows: Vec<Note>,
        }
        pub fn decode(args: &[seam::HostArg]) -> Result<Arguments, seam::Refusal> {
            if args.len() != 1 {
                return Err(seam::mismatch("save arguments"));
            }
            Ok(Arguments {
                rows: seam::argument(&args[0], "save.rows")?,
            })
        }
        pub fn reply(value: ()) -> Result<seam::HostValue, seam::Refusal> {
            Ok(seam::HostValue::Plan(value.into_plan()?, <()>::shape()))
        }
    }
}
pub fn entries() -> Vec<seam::HostBinding> {
    vec![seam::HostBinding {
        module: "notes:store",
        name: "save",
        operation: store::save::OPERATION,
        asynchronous: true,
        parameters: vec![("rows", <Vec<Note>>::shape())],
    }]
}
