//! The primitives' geometry, and what the producer refuses. No device.
#![cfg(not(target_arch = "wasm32"))]

use exact_game_3d::{AlphaMode, Material, Shadows, Shape, Solids, Sun, Vertex};
use exact_game_core::math::Vec3;
use exact_game_core::Settings;
use exact_game_render_core::Renderer;

fn primitives() -> [(&'static str, Shape); 5] {
    [
        ("cuboid", Shape::cuboid(Vec3::new(0.5, 1.0, 1.5))),
        ("plane", Shape::plane(2.0, 3.0)),
        ("sphere", Shape::sphere(0.7, 16)),
        ("cylinder", Shape::cylinder(0.4, 0.9, 12)),
        ("capsule", Shape::capsule(0.3, 0.6, 12)),
    ]
}

/// Every normal has unit length and points out of the shape's centre, every
/// triangle has area and turns counter-clockwise about its vertices' normals
/// (so a back face is culled), and the triangles close the shape: each edge is
/// drawn once in each direction, between positions that are equal, not near
/// (a seam's last vertex is its first, a pole is one point). A plane is open
/// and faces up.
fn sound(name: &str, shape: &Shape) -> Result<(), String> {
    let at = |i: u32| shape.vertices[i as usize];
    for v in &shape.vertices {
        if (v.normal.length() - 1.0).abs() > 1e-5 || v.normal.dot(v.position) < -1e-6 {
            return Err(format!("{name}: normal {:?} at {:?}", v.normal, v.position));
        }
    }
    let mut edges = Vec::new();
    for t in shape.indices.chunks(3) {
        let [a, b, c] = [at(t[0]), at(t[1]), at(t[2])];
        let face = (b.position - a.position).cross(c.position - a.position);
        let normal = a.normal + b.normal + c.normal;
        if face.length() < 1e-7 || face.dot(normal) <= 0.0 {
            return Err(format!(
                "{name}: triangle {t:?} turns {face:?} against {normal:?}"
            ));
        }
        // Exact: adding zero makes -0 and 0 one key.
        let key = |i: u32| {
            let p = at(i).position;
            [p.x, p.y, p.z].map(|f| (f + 0.0).to_bits())
        };
        edges.extend([
            (key(t[0]), key(t[1])),
            (key(t[1]), key(t[2])),
            (key(t[2]), key(t[0])),
        ]);
    }
    if name != "plane" {
        let mut sorted = edges.clone();
        sorted.sort();
        let count = |edge: &(_, _)| {
            let start = sorted.partition_point(|e| e < edge);
            sorted[start..].iter().take_while(|e| *e == edge).count()
        };
        for (from, to) in &edges {
            let (ahead, back) = (count(&(*from, *to)), count(&(*to, *from)));
            if (ahead, back) != (1, 1) {
                return Err(format!(
                    "{name}: edge {from:?} to {to:?} drawn {ahead} and {back}"
                ));
            }
        }
    }
    Ok(())
}

#[test]
fn every_primitive_is_closed_and_turns_out() {
    for (name, shape) in primitives() {
        sound(name, &shape).unwrap();
    }
}

#[test]
fn seeded_reversed_face_is_refused() {
    for (name, mut shape) in primitives() {
        shape.indices.swap(0, 1);
        assert!(sound(name, &shape).is_err(), "{name}");
    }
}

fn refusal(make: impl FnOnce() + std::panic::UnwindSafe) -> String {
    let error = std::panic::catch_unwind(make).unwrap_err();
    match error.downcast::<String>() {
        Ok(message) => *message,
        Err(error) => error.downcast_ref::<&str>().unwrap().to_string(),
    }
}

/// Every segment count a game may ask for closes exactly, for each turned
/// primitive.
#[test]
fn turned_primitives_close_at_every_segment_count() {
    for segments in 3..=256 {
        let shapes = [
            ("sphere", Shape::sphere(0.7, segments)),
            ("cylinder", Shape::cylinder(0.4, 0.9, segments)),
            ("capsule", Shape::capsule(0.3, 0.6, segments)),
        ];
        for (name, shape) in shapes {
            sound(name, &shape).unwrap_or_else(|e| panic!("{segments} segments: {e}"));
        }
    }
}

#[test]
fn seeded_open_seam_is_refused() {
    for (name, mut shape) in primitives().into_iter().skip(2) {
        // Move one vertex by one unit in the last place: a seam left open.
        let p = &mut shape.vertices[1].position;
        p.y = f32::from_bits(p.y.to_bits() + 1);
        assert!(sound(name, &shape).is_err(), "{name}");
    }
}

#[test]
fn cascades_out_of_their_range_are_refused() {
    for shadows in [
        Shadows::new().cascades(0),
        Shadows::new().cascades(4),
        Shadows::new().size(8),
        Shadows::new().distance(0.0),
        Shadows::new().distance(f32::NAN),
    ] {
        let message = refusal(move || Solids::new().shadows(shadows));
        assert!(message.contains("give one to three"), "{message}");
    }
}

#[test]
fn out_of_range_parameters_and_bad_shapes_are_refused() {
    let message = refusal(|| {
        Solids::new().material(Material::new([1.0; 3]).roughness(1.5));
    });
    assert!(message.contains("give each in its range"), "{message}");
    let message = refusal(|| drop(Shape::sphere(0.0, 8)));
    assert!(message.contains("positive"), "{message}");
    let message = refusal(|| drop(Shape::sphere(1.0, 2)));
    assert!(message.contains("from 3 to 256"), "{message}");
    let message = refusal(|| {
        let mut shape = Shape::plane(1.0, 1.0);
        shape.indices.extend([0, 1, 9]);
        Solids::new().shape(shape);
    });
    assert!(message.contains("past its 4 vertices"), "{message}");
}

/// A plane whose third vertex has this normal, given to a producer.
fn with_normal(normal: Vec3) -> Result<(), String> {
    let mut shape = Shape::plane(1.0, 1.0);
    shape.vertices[2] = Vertex::new(shape.vertices[2].position, normal);
    let given = std::panic::catch_unwind(|| {
        Solids::new().shape(shape);
    });
    given.map_err(|error| match error.downcast::<String>() {
        Ok(message) => *message,
        Err(_) => "refused".to_owned(),
    })
}

/// A normal is of unit length within a thousandth: a zero one and one of length
/// two are refused by their vertex; one a ten-thousandth long of unit passes.
#[test]
fn a_normal_not_of_unit_length_is_refused() {
    for normal in [Vec3::ZERO, Vec3::Y * 2.0, Vec3::Y * 0.998] {
        let message = with_normal(normal).unwrap_err();
        eprintln!("{normal:?}: {message}");
        assert!(
            message.contains("vertex 2") && message.contains("unit length"),
            "{message}"
        );
    }
    with_normal(Vec3::Y * 1.0001).unwrap();
}

/// A world with two suns, or a view with one of its own.
struct Suns<const VIEW: bool>;

impl<const VIEW: bool> exact_game_core::Game for Suns<VIEW> {
    type Args = ();
    fn registration() -> exact_game_core::Registration {
        exact_game_core::Registration::new().list(exact_game_3d::list())
    }
    fn setup(_: &mut exact_game_core::World, _: &()) {}
    fn tick(_: &mut exact_game_core::World, _: &exact_game_core::Input, _: &()) {}
    fn present(_: &exact_game_core::Read, p: &mut exact_game_core::Present, _: &Settings) {
        p.global(|out| {
            out.instance("sun").look(Sun::new(-Vec3::Y, 1.0));
            if !VIEW {
                out.instance("another").look(Sun::new(-Vec3::Y, 1.0));
            }
        });
    }
    fn view(_: &exact_game_core::Read, v: &mut exact_game_core::ViewTick) {
        if VIEW {
            v.instance("its own").look(Sun::new(-Vec3::Y, 1.0));
        }
    }
}

fn advance<G: exact_game_core::Game<Args = ()>>() {
    let mut sim = exact_game_core::Sim::new::<G>((), 1, Default::default()).unwrap();
    let size = exact_game_core::Size {
        width: 8.0,
        height: 8.0,
    };
    let mut view = exact_game_core::View::new(exact_game_core::ViewId(0), size, 1.0);
    let mut renderer = Renderer::new(Default::default(), 1, 1);
    let mut solids = Solids::new();
    solids.shape(Shape::plane(1.0, 1.0));
    renderer.add(solids);
    renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
}

#[test]
fn a_second_sun_and_a_view_s_own_are_refused() {
    let message = refusal(advance::<Suns<false>>);
    assert!(message.contains("two owners declare a `Sun`"), "{message}");
    let message = refusal(advance::<Suns<true>>);
    assert!(message.contains("a view declares a `Sun`"), "{message}");
}

/// A world whose sun casts shadows.
struct Casting;

impl exact_game_core::Game for Casting {
    type Args = ();
    fn registration() -> exact_game_core::Registration {
        exact_game_core::Registration::new().list(exact_game_3d::list())
    }
    fn setup(_: &mut exact_game_core::World, _: &()) {}
    fn tick(_: &mut exact_game_core::World, _: &exact_game_core::Input, _: &()) {}
    fn present(_: &exact_game_core::Read, p: &mut exact_game_core::Present, _: &Settings) {
        p.global(|out| {
            out.instance("sun")
                .look(Sun::new(-Vec3::Y, 1.0).shadows(true));
        });
    }
    fn view(_: &exact_game_core::Read, _: &mut exact_game_core::ViewTick) {}
}

/// A sun that casts, under a producer given no cascades, is refused with its
/// fix.
#[test]
fn a_casting_sun_without_cascades_is_refused() {
    let message = refusal(advance::<Casting>);
    assert!(message.contains("`Solids::shadows`"), "{message}");
}

/// A blended material, under a producer not told it draws panes, is refused
/// when the producer is added, with its fix; told, it is added.
#[test]
fn a_blended_material_without_panes_is_refused() {
    let solids = |panes: bool| {
        let mut solids = Solids::new();
        solids.shape(Shape::plane(1.0, 1.0));
        solids.material(Material::new([1.0; 3]).alpha(AlphaMode::Blended));
        if panes {
            solids.panes();
        }
        Renderer::new(Default::default(), 1, 1).add(solids);
    };
    let message = refusal(move || solids(false));
    assert!(message.contains("`Solids::panes`"), "{message}");
    solids(true);
}
