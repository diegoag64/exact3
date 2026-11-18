#[allow(dead_code)]
pub fn catalogue(simulator: bool) -> exact_apple_tool::Result<()> {
    exact_apple_tool::build::prebuild(simulator)
}
