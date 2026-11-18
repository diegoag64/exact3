// Registry names and their fields in the engine's typed link record.
macro_rules! apple_links {
    ($emit:ident) => { $emit! {
        requests => requests [request], transport => transport [request],
        router => router [core], lists => lists [core], canvas => canvas [core], format => format [core],
        geometry => geometry [core], surface => surface_answer [core], keyframes => keyframes [core]
    } };
}
