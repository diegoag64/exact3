use std::path::Path;
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("build") {
        let options = exact_static_web::Build {
            app: args[1].clone().into(),
            out: args[2].clone().into(),
            development: true,
            fragment: None,
        };
        let result = exact_static_web::build(&options);
        println!("{result:?}");
        std::process::exit(result.exit_code as i32);
    }
    if args.first().map(String::as_str) == Some("platform") {
        use exact_kernel::style::metrics::{set_column, Column};
        let column = match args.get(1).map(String::as_str) {
            Some("web") => Column::Web,
            Some("neutral") => Column::Neutral,
            Some("ios") => Column::Ios,
            Some("mac") => Column::Mac,
            Some("material") => Column::Material,
            Some("terminal") => Column::Terminal,
            _ => {
                eprintln!("name a platform column");
                std::process::exit(1);
            }
        };
        set_column(column);
        let result = layout_protocol::platform::run();
        println!("{}", serde_json::to_string(&result).unwrap());
        if result["failures"].as_array().unwrap().len() > 0 {
            std::process::exit(1);
        }
        return;
    }
    if args.first().map(String::as_str) == Some("filesystem-probe") {
        let root = Path::new(&args[1]);
        if let Err(e) = layout_protocol::isolation::confine(root) {
            eprintln!("{e}");
            std::process::exit(2);
        }
        let inside = std::fs::read_to_string(root.join("GUIDE.md"));
        let outside = std::fs::read_to_string(&args[2]);
        println!(
            "inside-readable={}; outside-denied={}",
            inside.is_ok(),
            matches!(&outside,Err(e) if e.kind()==std::io::ErrorKind::PermissionDenied)
        );
        let tools_read_only = std::fs::write(root.join("tools/denied"), "seed").is_err();
        println!("tools-read-only={tools_read_only}");
        if inside.is_err() || outside.is_ok() || !tools_read_only {
            std::process::exit(1);
        }
        if args.get(3).map(String::as_str) == Some("build") {
            let child = std::process::Command::new(
                root.join("tools")
                    .join(args.get(4).map(String::as_str).unwrap_or("exact")),
            )
            .arg("build")
            .arg(root.join("app"))
            .arg(root.join("app/publication"))
            .stdin(std::process::Stdio::inherit())
            .output();
            let ok = child.as_ref().is_ok_and(|c| c.status.success())
                && root.join("app/publication/index.html").is_file();
            println!("prebuilt-tool-build={ok}");
            if !ok {
                eprintln!(
                    "{}",
                    child
                        .map(|c| String::from_utf8_lossy(&c.stderr).into_owned())
                        .unwrap_or_else(|e| e.to_string())
                );
                std::process::exit(1);
            }
        }
        return;
    }
    let result = match args.first().map(String::as_str) {
        Some("package-probe") => {
            let root = Path::new(&args[1]);
            let arm = match args[3].as_str() {
                "C" => layout_protocol::Arm::C,
                "D" => layout_protocol::Arm::D,
                _ => {
                    eprintln!("name C or D defaults");
                    std::process::exit(1);
                }
            };
            match layout_protocol::isolation::directory(root, arm, &[args[2].clone().into()]) {
                Ok(()) => Ok(serde_json::json!({"packaged":true})),
                Err(e) => Err(e),
            }
        }
        Some("draw") => layout_protocol::draw::draw(Path::new("../..")),
        Some("migration") => layout_protocol::migration::reading(Path::new("../..")),
        _ => Err("use draw or migration".into()),
    };
    match result {
        Ok(value) => {
            println!("{}", serde_json::to_string_pretty(&value).unwrap());
            if value["complete"] == false {
                std::process::exit(1);
            }
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
