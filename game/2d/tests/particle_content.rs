//! Installation checks the compiled rows as well as the content's capabilities.
#[cfg(debug_assertions)]
use exact_game_2d::Sprites;
#[cfg(debug_assertions)]
use exact_game_fx::{Content, Effect, Frame, Named, Prepared, Refusal};

#[cfg(debug_assertions)]
struct HiddenRegions;
#[cfg(debug_assertions)]
impl Content for HiddenRegions {
    fn regions(&self) -> bool {
        false
    }
    fn compile(self, hz: u32, cells: u32) -> Result<Prepared, Refusal> {
        (&[Named::new(
            "hidden-frames",
            Effect::burst(1).frames(&[Frame::Cell(0)]).definition(),
        )])
            .compile(hz, cells)
    }
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(
    expected = "effect hidden-frames, field content.regions: declare the regions capability"
)]
fn seeded_content_hiding_its_regions_is_refused() {
    Sprites::without_atlas().particles(HiddenRegions);
}

#[test]
fn ordinary_places_keep_their_compact_layout() {
    assert_eq!(std::mem::size_of::<exact_game_render_core::Placed>(), 28);
}
