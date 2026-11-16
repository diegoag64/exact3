// Registry names and their fields in the engine's typed link record.
macro_rules! apple_links {
    ($emit:ident) => { $emit! {
        router => router, lists => lists, canvas => canvas, format => format,
        geometry => geometry, surface => surface_answer, keyframes => keyframes
    } };
}
