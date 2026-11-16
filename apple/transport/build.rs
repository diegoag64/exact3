use super::*;
pub fn select(plan: &exact_plan::Plan, out: &Path, sdk: &str, triple: &str, development: bool, sources: &mut Vec<PathBuf>) -> Result<()> {
    if plan.fetches.is_empty() { return Ok(()) }
    sources.extend([archive(out,sdk,triple,development)?,root().join("apple/transport/TransportHost.swift")]);Ok(())
}
pub fn archive(out: &Path, sdk: &str, triple: &str, development: bool) -> Result<PathBuf> {
    let source=root().join("apple/transport/Carrier.swift");
    let header=source.with_extension("h");
    fs::copy(&header,out.join("Carrier.h")).map_err(|e|e.to_string())?;
    let archive=out.join("libExactTransport.a");
    let mut args=strings(&["swiftc","-Osize","-whole-module-optimization","-swift-version","5","-parse-as-library","-emit-library","-static","-emit-module","-module-name","ExactTransport","-sdk",sdk,"-target",triple,"-import-objc-header"]);
    args.push(header.display().to_string());args.extend(strings(&["-I",out.to_str().unwrap(),"-I",root().join("apple/include").to_str().unwrap()]));
    source_paths(&mut args, out, sdk);
    if development {args.extend(strings(&["-D","DEVELOPMENT"]));}
    args.extend([source.display().to_string(),"-emit-module-path".into(),out.join("ExactTransport.swiftmodule").display().to_string(),"-o".into(),archive.display().to_string()]);run("xcrun",&args)?;
    Ok(archive)
}
pub fn byte_specimens(options: Options) -> Result<(Product,Product,Product,Product)> {
    Ok((app_product(options,"hello",false,false)?,app_product(options,"hello",true,true)?,app_product(options,"notes",false,false)?,app_product(options,"notes",true,false)?))
}
pub fn prebuild(mut args: Vec<String>) -> Result<()> { for piece in ["exact-apple-transport", "exact-apple-session"] { args[3]=piece.into(); run("cargo", &args)?; } Ok(()) }
