use exact_runner::{DataError, DataSource, Value};

pub struct App;

impl DataSource for App {
    fn app_id(&self) -> &str {
        "org.exact.app-calls"
    }

    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        let [name] = args else {
            return Err(DataError::BadArguments(source.into()));
        };
        let name = name
            .as_str()
            .ok_or_else(|| DataError::BadArguments(source.into()))?;
        let title = match source {
            "greet" if name == "Terminate" => std::process::exit(3),
            "greet" => format!("Hello {name}"),
            "nearest" => {
                if let Some(marker) = std::env::var_os("EXACT_TEST_HOLD_NEAREST") {
                    std::fs::write(marker, [])
                        .map_err(|e| DataError::Unavailable(e.to_string()))?;
                    std::thread::sleep(std::time::Duration::from_secs(60));
                    return Ok(Value::record(vec![Value::from(
                        "Answer from the retired carrier",
                    )]));
                }
                format!("Station near {name}")
            }
            _ => return Err(DataError::UnknownSource(source.into())),
        };
        Ok(Value::record(vec![Value::from(title)]))
    }
}
