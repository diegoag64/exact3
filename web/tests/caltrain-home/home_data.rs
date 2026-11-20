//! Fixed publication answers from the native timetable.

use super::timetable::{Caltrain, DAY_START_MS, STATIONS};
use exact_runner::{DataError, DataSource, Value};
use std::{fmt::Write, fs, path::Path};

pub(super) struct HomeAnswers([(&'static str, Vec<Value>, Value); 4]);

impl HomeAnswers {
    pub(super) fn read() -> Self {
        let mut native = Caltrain;
        let location = native.query("defaultLocation", &[]).unwrap();
        let nearest_args = vec![location.clone(), Value::Number(3.0)];
        let stations_args = vec![location.clone()];
        let nearest = native.query("nearest", &nearest_args).unwrap();
        let stations = native.query("stations", &stations_args).unwrap();
        let boards = STATIONS
            .iter()
            .map(|station| {
                let id = Value::str(station.id);
                let [north, south] = ["north", "south"].map(|direction| {
                    native
                        .query(
                            "board",
                            &[
                                id.clone(),
                                Value::str(direction),
                                Value::Number(DAY_START_MS),
                            ],
                        )
                        .unwrap()
                });
                Value::record(vec![id, north, south])
            })
            .collect();
        Self([
            ("defaultLocation", vec![], location),
            ("nearest", nearest_args, nearest),
            ("stations", stations_args, stations),
            ("dailyBoards", vec![], Value::list(boards)),
        ])
    }

    pub(super) fn write_crate_source(&self, entry: &Path) {
        // The evaluator projects literal query arms from one app-local library.
        let mut source = String::from(
            "use exact_runner::{DataError, DataSource, Value};\n\
             pub struct HomeAnswers;\n\
             impl DataSource for HomeAnswers {\n\
             fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {\n\
             match source {\n",
        );
        for (name, args, answer) in &self.0 {
            let args = Value::list(args.clone()).to_bytes();
            let answer = answer.to_bytes();
            writeln!(source, "{name:?} => decode(args, &{args:?}, &{answer:?}),").unwrap();
        }
        source.push_str(
            r#"other => Err(DataError::UnknownSource(other.into())),
}
}
}

fn decode(args: &[Value], expected: &[u8], answer: &[u8]) -> Result<Value, DataError> {
    if Value::list(args.to_vec()).to_bytes() != expected {
        return Err(DataError::BadArguments("expected fixed Home publication arguments".into()));
    }
    Value::from_bytes(answer).map_err(|error| DataError::Unavailable(format!("{error:?}")))
}
"#,
        );
        fs::write(entry, source).unwrap();
    }
}

impl DataSource for HomeAnswers {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        let (_, expected, answer) = self
            .0
            .iter()
            .find(|(name, _, _)| *name == source)
            .ok_or_else(|| DataError::UnknownSource(source.into()))?;
        if args != expected {
            return Err(DataError::BadArguments(
                "expected fixed Home publication arguments".into(),
            ));
        }
        Ok(answer.clone())
    }
}

#[test]
#[ignore = "awaits field-aware Rust bake answers"]
fn rust_bake_refuses_reordered_same_type_caltrain_fields() {
    let bake = |fields| {
        let source = format!(
            "shape Location\n{fields}\n\ncomponent App\n  resource location = defaultLocation() as shape Location\n  view\n    text location.lat.toString() testId=\"latitude\"\n"
        );
        let plan = contract::compile(&source).unwrap();
        let entry = exact_static_web::RustBakeEntry::new(&plan).unwrap();
        let mut answers = HomeAnswers::read();
        let mut calls = 0;
        let baked = entry.evaluate(|request| {
            let Value::Record(values) = Value::from_bytes(request).unwrap() else {
                panic!("expected the Rust bake request record");
            };
            let [source, Value::List(args)] = values.as_ref() else {
                panic!("expected the source name and arguments");
            };
            calls += 1;
            answers
                .query(source.as_str().unwrap(), args)
                .map_err(|error| {
                    exact_static_web::RustBakeRefusal::new("probe.source", format!("{error:?}"))
                })
        });
        assert_eq!(calls, 1);
        baked
    };
    let latitude = |plan| {
        let runner = exact_runner::Runner::boot(
            plan,
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let node = super::node(&runner, "latitude");
        runner
            .kernel()
            .node(node)
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text)
            .unwrap()
            .to_owned()
    };
    let control = latitude(bake("  lat: number\n  lon: number").unwrap());
    match bake("  lon: number\n  lat: number") {
        Ok(plan) => panic!(
            "the reordered Rust bake was accepted, and latitude rendered {} (control: {control})",
            latitude(plan)
        ),
        Err(error) => {
            assert_eq!(error.source.as_deref(), Some("defaultLocation"));
            assert!(
                error.detail.contains("lat") && error.detail.contains("lon"),
                "{error:?}"
            );
        }
    }
}
