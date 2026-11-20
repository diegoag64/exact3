macro_rules! scene_headers {
    ($c:ident, $swift:ident, $suffix:literal) => {
        pub const $c: &str = scene_header_pair!($suffix).0;
        pub const $swift: &str = scene_header_pair!($suffix).1;
    };
}
macro_rules! scene_header_pair {
    ($suffix:literal) => {
        (
            include_str!(concat!(env!("OUT_DIR"), "/Scene", $suffix, ".h")),
            include_str!(concat!(env!("OUT_DIR"), "/Scene", $suffix, ".swift")),
        )
    };
}
