# Caltrain Home canvas census

| Canvas | Drawer and operation counts | Frame driver | Size and inputs |
|---|---|---|---|
| Sky (`glass`, on by default) | GPU module. Zero Canvas 2D calls. Each frame clears and draws two full-screen triangles in two passes. The compose shader has 11 texture sample sites: five for the sky, five for current children and one for previous children. | Requests another frame after every render. The frame clock drives the sky and material animation, and a changed child texture can start a 320 ms crossfade after 100 ms of quiet. | Fills the covered viewport. The sky pass uses one quarter of each dimension, at least one pixel. The composition uses the full surface. Reads material, a seed from the selected station, the frame clock, and current and previous child textures. |
| Line map (`map`) | App data crate, called at runtime. One `clearRect`, up to two fill-style sets and up to two `fillRect` calls. An empty line only clears. The second fill draws the next northbound train when both the station and departure are present. Zero path, stroke, transform, image or text calls. | The app's one-second timer updates `nowMs`, which changes the surface arguments. The drawer returns false and requests no animation frame. | Width 100%, height 15em, transparent drawing over a styled card. Reads frame width and height, ordered station IDs, selected ID, northbound departure times, `nowMs` and the authored 16 or 24 point em. Station names and dots are ordinary children. |
| Deck (`stack`, off by default) | GPU module. Zero Canvas 2D calls. One clear per pass and one six-vertex quad per visible, textured card. The fragment shader has one texture sample site. | A change of inputs or children updates targets. Frames integrate the card poses against the frame clock and continue while unsettled. | Width 100%, height 460 points. Reads the board (IDs and departure times), focused ID, open flag, `nowMs`, frame dimensions, and one captured child texture and geometry per card. |

Counts come from the app's Contract, the map drawer and the pinned GPU module's
two render functions and shaders. Text is presented by the children of the
three surfaces. There is no app-supplied image read by a Canvas 2D operation.

1. Present a recorded list and verify its revision delivery on UIKit. This is a testable prerequisite; Home has zero recorded lists.
2. Carry the map drawer, its committed arguments and laid-out box to the data executor and publish its accepted list. This supplies the only Canvas 2D surface on Home.
3. Carry the GPU surfaces and child textures. The default Sky needs this slice to open the authored Home. The optional Deck also needs it, with separate child textures and card placement.
