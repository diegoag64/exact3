//! A prebuilt author tool: its default set is fixed when it is built.
#![allow(unexpected_cfgs)]
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 3 || args[0] != "build" {
        eprintln!("use build APP NEW_OUTPUT");
        std::process::exit(1);
    }
    let app = std::path::PathBuf::from(&args[1]);
    let manifest = app.join("app.json");
    let result = (|| -> Result<i32, String> {
        let mut value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        #[cfg(layout_author_d)]
        let defaults = "D";
        #[cfg(not(layout_author_d))]
        let defaults = "C";
        value["layoutDefaults"] = serde_json::Value::String(defaults.into());
        std::fs::write(&manifest, serde_json::to_vec_pretty(&value).unwrap())
            .map_err(|e| e.to_string())?;
        let result = exact_static_web::build(&exact_static_web::Build {
            app,
            out: args[2].clone().into(),
            development: true,
            fragment: None,
        });
        println!("{result:?}");
        Ok(result.exit_code as i32)
    })();
    match result {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
