//! The kinds a sprite producer draws beside its sprites, as a public list.

impl crate::Sprites {
    /// The kinds a producer draws beside its sprites, each with the builder method
    /// that selects it, in the order they select their shader's text. A tool that
    /// enumerates every shader the producer can assemble walks this list.
    pub const KINDS: [(&'static str, &'static str); 5] = [
        ("shapes", "shapes"),
        ("numbers", "numbers"),
        ("text", "text"),
        ("pixel placement", "pixel_art"),
        ("particles", "particles"),
    ];
}
