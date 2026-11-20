//! Layout of manifest-declared standalone drawer arguments.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fmt::Write;

const FRAME_BYTES: usize = 24;

enum Shape {
    Scalar(Scalar),
    Record(Vec<Scalar>),
    List(Box<Shape>),
}

enum Scalar {
    Number,
    Text,
    Boolean,
}

impl Scalar {
    fn parse(shape: &Value) -> Result<Self, &'static str> {
        match shape.as_str() {
            Some("n") => Ok(Self::Number),
            Some("s") => Ok(Self::Text),
            Some("b") => Ok(Self::Boolean),
            _ => Err("expected number, string or boolean"),
        }
    }

    fn rust(&self) -> &'static str {
        match self {
            Self::Number => "f64",
            Self::Text => "Text",
            Self::Boolean => "Boolean",
        }
    }

    fn write(&self, js: &mut String, at: &str, value: &str) {
        let put = match self {
            Self::Number => "number",
            Self::Text => "text",
            Self::Boolean => "boolean",
        };
        write!(js, "{put}({at},{value});").unwrap();
    }
}

impl Shape {
    fn parse(shape: &Value, in_list: bool) -> Result<Self, &'static str> {
        if let Ok(scalar) = Scalar::parse(shape) {
            return Ok(Self::Scalar(scalar));
        }
        match shape.as_array().map(Vec::as_slice) {
            Some([tag, item]) if tag == "l" => {
                if in_list {
                    return Err("nested list");
                }
                Ok(Self::List(Box::new(Self::parse(item, true)?)))
            }
            Some([tag, fields @ ..]) if tag == "r" => {
                if fields.is_empty() {
                    return Err("empty record");
                }
                let fields = fields.iter().map(|field| match tag_of(field) {
                    "l" | "list" if in_list => Err("nested list"),
                    "l" | "list" => Err("list in a record"),
                    "r" | "record" => Err("nested record"),
                    "o" | "option" => Err("option"),
                    _ => Scalar::parse(field),
                });
                Ok(Self::Record(fields.collect::<Result<_, _>>()?))
            }
            _ if matches!(tag_of(shape), "o" | "option") => Err("option"),
            _ => Err("expected number, string, boolean, list or flat record"),
        }
    }

    fn size(&self) -> usize {
        match self {
            Self::Scalar(_) | Self::List(_) => 8,
            Self::Record(fields) => fields.len() * 8,
        }
    }

    fn write_js(&self, js: &mut String, at: &str, value: &str) {
        match self {
            Self::Scalar(scalar) => scalar.write(js, at, value),
            Self::Record(fields) => {
                write!(js, "record({value},{});", fields.len()).unwrap();
                for (i, scalar) in fields.iter().enumerate() {
                    scalar.write(js, &format!("{at}+{}", i * 8), &format!("{value}[{i}]"));
                }
            }
            Self::List(item) => {
                write!(js, "list({at},{value},{},(at,row)=>{{", item.size()).unwrap();
                item.write_js(js, "at", "row");
                js.push_str("});");
            }
        }
    }

    fn rust_type(&self, index: usize, definitions: &mut String) -> String {
        match self {
            Self::Scalar(scalar) => scalar.rust().to_owned(),
            Self::Record(fields) => {
                write!(
                    definitions,
                    "#[repr(C)]\n#[derive(Clone, Copy)]\nstruct Arg{index}Row {{\n"
                )
                .unwrap();
                for (i, scalar) in fields.iter().enumerate() {
                    writeln!(definitions, "    f{i}: {},", scalar.rust()).unwrap();
                }
                definitions.push_str("}\n");
                format!("Arg{index}Row")
            }
            Self::List(item) => format!("List<{}>", item.rust_type(index, definitions)),
        }
    }
}

fn tag_of(value: &Value) -> &str {
    value
        .as_str()
        .or_else(|| value.get(0)?.as_str())
        .unwrap_or("")
}

pub struct Layout {
    args: Vec<Shape>,
    id: u32,
}

impl Layout {
    pub fn read(args: &[Value]) -> Result<Self, String> {
        let mut hash = Sha256::new();
        hash.update(b"exact-rectangle-drawer-v1\0");
        hash.update(serde_json::to_vec(args).unwrap());
        let id = u32::from_le_bytes(hash.finalize()[..4].try_into().unwrap());
        let args = args
            .iter()
            .enumerate()
            .map(|(i, shape)| {
                Shape::parse(shape, false)
                    .map_err(|reason| format!("drawer argument {} refuses {reason}", i + 1))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { args, id })
    }

    pub(crate) fn len(&self) -> usize {
        self.args.len()
    }

    pub(crate) fn javascript(&self) -> String {
        let size = FRAME_BYTES + self.args.iter().map(Shape::size).sum::<usize>();
        let mut js = format!("(args,box,scale)=>packDrawing({size},(number,text,boolean,list,record)=>{{number(0,box.width);number(8,box.height);number(16,scale);");
        let mut offset = FRAME_BYTES;
        for (i, shape) in self.args.iter().enumerate() {
            shape.write_js(&mut js, &offset.to_string(), &format!("args[{i}]"));
            offset += shape.size();
        }
        js.push_str("})");
        format!("[{},{js}]", self.id)
    }

    /// Emits the Rust declarations included by an authored drawer crate.
    pub fn rust(&self) -> String {
        let mut fields = String::from("    width: f64,\n    height: f64,\n    scale: f64,\n");
        let mut definitions = format!("const DRAW_LAYOUT: u32 = {};\n", self.id);
        for (i, shape) in self.args.iter().enumerate() {
            let ty = shape.rust_type(i, &mut definitions);
            writeln!(fields, "    a{i}: {ty},").unwrap();
        }
        format!("{definitions}#[repr(C)]\nstruct Args {{\n{fields}}}\n")
    }
}

#[test]
fn seeded_shapes_refuse_the_unsupported_argument_by_name() {
    use serde_json::json;
    for (shape, reason) in [
        (json!(["l", ["l", "n"]]), "nested list"),
        (json!(["l", ["r", "s", ["l", "s"]]]), "nested list"),
        (json!(["r", "n", ["r", "s"]]), "nested record"),
        (json!(["o", "n"]), "option"),
        (json!(["l", ["r", "o"]]), "option"),
        (json!(["r"]), "empty record"),
    ] {
        assert_eq!(
            Layout::read(&[json!("n"), shape]).err().unwrap(),
            format!("drawer argument 2 refuses {reason}")
        );
    }
    let other = Layout::read(&[json!(["r", "n", "b"]), json!(["l", "s"])]).unwrap();
    assert!(other.rust().contains("a1: List<Text>"));
    assert!(other.javascript().contains("list(40,args[1],8,"));
}
