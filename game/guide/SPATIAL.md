# Spatial physics and pictures

## Build a compound and drive its load

A body owns one entity per collider. For a deck and a rail, make two `BodyShape` values, offset the rail in the root's frame, and pass both to one `spawn_body`. With `exact_game_physics_3d` imported as `physics`, the placements look like this.

```rust
use exact_game_core::{math::{Pose, Vec3}, Entity, World};
use exact_game_physics_3d::{self as physics, BodyDef, BodyShape, JointDef, Motion, Shape, StepError};

fn rig(w: &mut World, pose: Pose, weight: Entity, length: f32) -> Result<Entity, StepError> {
    let deck = BodyShape::new(Shape::Box { half: Vec3::new(0.82, 0.10, 0.65) });
    let mut rail = BodyShape::new(Shape::Box { half: Vec3::new(0.06, 0.20, 0.65) });
    rail.pose.translation = Vec3::new(0.76, 0.30, 0.);
    let ferry = physics::spawn_body(w, BodyDef::new(Motion::Kinematic, pose), &[deck, rail])?;
    let mut joint = JointDef::distance(ferry, weight, length);
    joint.anchors[0] = rail.pose.translation;
    physics::spawn_joint(w, joint)?;
    Ok(ferry)
}

fn drop_parcel(w: &mut World, pose: Pose) -> Result<Entity, StepError> {
    let mut def = BodyDef::new(Motion::Dynamic, pose);
    def.linear_velocity = -Vec3::Y * 120.;
    def.swept = true;
    physics::spawn_body(w, def, &[BodyShape::new(Shape::Sphere { radius: 0.1 })])
}
```

Use `physics::body_parts(w, ferry)` to find the entities to dress. Each part's `Transform` is local to the root. Collect the entities before inserting a component on them.

Each joint anchor is local to its own root. The second anchor defaults to the weight's origin. Initial velocity is in world units per second. A swept strike can precede a lasting contact by a tick. Save the strike if a rule needs both.

A contact frequency must be positive and at most a quarter of the substep rate. When a step refuses `contact_hertz`, `StepError::FrequencyRange(range)` gives the inclusive limit for that world as `range.max_hz()` in Hz. At 30 Hz with one substep the limit is about 7.5 Hz.

## Seal a mesh or hull

A triangular plate facing up has its vertices in this order. The first seal checks the individual mesh. The second puts it in the world's indexed shape table.

```rust
use exact_game_core::{math::{Pose, Vec3}, Entity, World};
use exact_game_physics_3d::{self as physics, BodyDef, BodyShape, Motion, ShapeSource,
                            Shapes3D, StepError, TriMesh3D};

fn build_plate(w: &mut World) -> Result<Entity, StepError> {
    let plate = TriMesh3D::seal(vec![Vec3::ZERO, Vec3::Z, Vec3::X], vec![[0, 1, 2]])?;
    w.insert_resource(Shapes3D::seal(vec![], vec![plate])?);
    let surface = BodyShape::new(ShapeSource::terrain(0));
    physics::spawn_body(w, BodyDef::new(Motion::Static, Pose::IDENTITY), &[surface])
}
```

For a solid, `ConvexHull3D::seal(vertices, faces)?` takes one vector of outward-wound vertex indices per face. Supply the hulls in the first vector of `Shapes3D::seal(hulls, meshes)?`. Hulls and meshes each start at index zero. A body can contain both primitive parts and parts made with `BodyShape::new(ShapeSource::convex(0))`.

## Light a native view

Register `exact_game_3d::list()`. In the producers function given to the native start, register shapes and materials, add the solids and lit post producer, then request lighting for the host's view.

```rust
use exact_game_3d::{Material, Shape, Solid, Solids};
use exact_game_core::{math::Vec3, ViewId};
use exact_game_post::Post;
use exact_game_render_core::Renderer;

fn light_deck(renderer: &mut Renderer) -> Solid {
    let mut solids = Solids::new();
    let deck = solids.shape(Shape::cuboid(Vec3::new(0.82, 0.10, 0.65)));
    let teal = solids.material(Material::new([0.05, 0.40, 0.36]));
    renderer.add(solids);
    renderer.add(Post::builtins().lit());
    renderer.light(ViewId(0));
    Solid::new(deck, teal)
}
```

Use the same ids in the entity's `Solid::new(deck, teal)` look. A fixed palette can name its slots and check the ids returned at producer setup. In a global presentation scope, give one instance an `Environment::day()` and another a `Sun::new(direction, illuminance)`. The direction points from the sun toward the scene.

## Check the delivered pixels

A scenario can check an entity's projected size with `Look::entity(entity, 0).inside_view().at_least(width, height)`. Attach the game's producers to its renderer as in chapter 13. To check actual pixels as well, pass a normal held command to the native runner.

```rust
use exact_game_core::Game;
use exact_game_native::{held, Command, Options};

fn check_parcel<G: Game>(options: &Options<G>, input: &str, parcel: [u32; 2]) -> Result<(), String> {
    let flags = ["--held", "--ticks", "231", "--input", input, "--screenshot", "delivery.png"];
    let command = Command::parse(flags.map(String::from))?;
    let (_world, drawn) = held::run(options, &command)?;
    let [width, height] = drawn.report.pixels;
    let rgba = drawn.picture.expect("screenshot requested");
    assert_eq!(rgba.len(), (width * height * 4) as usize);
    let [x, y] = parcel;
    assert!(x < width && y < height);
    let i = (4 * (y * width + x)) as usize;
    let [r, g, b] = [rgba[i], rgba[i + 1], rgba[i + 2]];
    assert!(r > 170 && r > g.saturating_add(30) && g > b.saturating_add(25), "gold parcel");
    Ok(())
}
```

Choose a pixel inside the expected parcel at the held viewport size. The first return value gives access to the same simulation through `sim()`. Check the colour of the parcel and its carrier in a region around their destination, and the carrier's absence at its starting location. The runner returns the readback in memory. The CLI's separate write step writes the PNG.

On Linux, “no adapter” can mean the Vulkan loader or driver is missing from the process's search path. An existing software Vulkan installation also works headlessly. Put its loader directory on `LD_LIBRARY_PATH` and point `VK_ICD_FILENAMES` at its ICD JSON for the run.
