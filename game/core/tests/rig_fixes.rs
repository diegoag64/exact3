mod untaped {
    const TAPED: bool = false;
    include!("rig/rig_fixes.rs");
}
mod taped {
    const TAPED: bool = true;
    include!("rig/rig_fixes.rs");
}
