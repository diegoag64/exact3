mod untaped {
    const TAPED: bool = false;
    include!("rig/rig.rs");
}
mod taped {
    const TAPED: bool = true;
    include!("rig/rig.rs");
}
