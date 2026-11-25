//! Exhaustive field coverage runs through the producer, including change and removal.
use super::*;
use exact_game_core::math::Pose;
use exact_game_core::*;
use exact_game_render_core::Renderer;
use exact_gpu_device::Capabilities;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Stage(u32);
components! { saved: [Stage], }
fn samples(n: u32) -> (Sprite, Shape, Number) {
    let a = n == 0;
    (
        Sprite::cell(1, Vec2::new(2. + n as f32, 4.))
            .region(if a {
                Region::Cell(1)
            } else {
                Region::Rect {
                    x: 2,
                    y: 0,
                    width: 2,
                    height: 2,
                }
            })
            .tint(if a {
                [255, 128, 0, 255]
            } else {
                [100, 80, 60, 128]
            })
            .layer(-3 + n as i16)
            .order(Order::Key(123 + n as i32))
            .blend(if a { Blend::Opaque } else { Blend::Add })
            .pivot(if a { Vec2::new(0.5, 0.5) } else { Vec2::ZERO })
            .flip([!a, a]),
        Shape::rounded_box(Vec2::new(2., 3.), 0.5, [20, 40, 60, 255])
            .fill(if a {
                [20, 40, 60, 255]
            } else {
                [60, 40, 20, 180]
            })
            .kind(if a {
                ShapeKind::Box {
                    half: Vec2::new(2., 3.),
                    corner: 0.5,
                }
            } else {
                ShapeKind::Line {
                    to: Vec2::new(10., 0.),
                    width: 2.,
                }
            })
            .outline(1. + n as f32, [100, 80, 60, 255])
            .layer(2 + n as i16)
            .order(Order::Key(-200 - n as i32))
            .blend(Blend::Alpha),
        Number::new(
            if a { -12 } else { 1256 },
            7. + n as f32,
            [100, 200, 255, 180],
        )
        .digits(if a { 4 } else { 6 })
        .zero_pad(!a)
        .decimals(if a { 2 } else { 1 })
        .percent(a)
        .minutes_seconds(!a)
        .blend(if a { Blend::Alpha } else { Blend::Add })
        .layer(8 + n as i16)
        .order(Order::Key(300 + n as i32)),
    )
}
struct Fields;
impl Game for Fields {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list()).list(super::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Stage(0), Transform(Pose::IDENTITY)));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Stage>(w, |_, s, out| {
            if s.0 < 2 {
                let (a, b, c) = samples(s.0);
                out.look(a);
                out.look(b);
                out.look(c);
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(64.)));
    }
}
#[derive(Clone)]
struct Captured {
    words: [u32; 2],
    sort: u64,
    bytes: Vec<u8>,
}
struct Capture {
    inner: Sprites,
    rows: Rc<RefCell<Vec<Captured>>>,
}
impl Producer for Capture {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.inner.register(r)
    }
    fn sync(&mut self, c: &Changes<'_>, r: &mut Records<'_>) {
        self.inner.sync(c, r)
    }
    fn draw(&self, role: Role, p: &mut Pass<'_>) {
        self.inner.draw(role, p)
    }
    fn report(&self, v: &ViewMath, out: &mut Reported<'_>) {
        self.inner.report(v, out);
        out.each(|p| {
            self.rows.borrow_mut().push(Captured {
                words: p.record.words,
                sort: p.record.sort,
                bytes: p.payload.to_vec(),
            });
            None
        });
    }
}
fn f(r: &Captured, i: usize) -> f32 {
    f32::from_le_bytes(r.bytes[i * 4..i * 4 + 4].try_into().unwrap())
}
fn check(fault: bool) {
    let rows = Rc::new(RefCell::new(Vec::new()));
    #[allow(unused_mut)]
    let mut inner = Sprites::new(Atlas::flat(2, 2, &[[255; 4]; 4]))
        .shapes()
        .numbers();
    #[cfg(debug_assertions)]
    if fault {
        inner.inject(Fault2d::IgnoreFlipPivotRegion);
    }
    let _ = fault;
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Capture {
        inner,
        rows: rows.clone(),
    });
    let mut sim = Sim::new::<Fields>((), 1, Identity::default()).unwrap();
    let mut v = View::new(
        ViewId(0),
        Size {
            width: 256.,
            height: 256.,
        },
        1.,
    );
    for n in 0..3 {
        sim.edit(|w| w.query::<&mut Stage>().for_each(|mut s| s.0 = n));
        r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
        rows.borrow_mut().clear();
        let report = r.report(&sim, &v, 1.);
        let held = rows.borrow();
        if n == 2 {
            assert!(
                held.is_empty() && report.seen.is_empty(),
                "removed looks remove all records"
            );
            continue;
        }
        let (sprite, shape, number) = samples(n);
        let Sprite {
            region,
            size,
            tint,
            layer,
            order,
            blend,
            pivot,
            flip,
        } = sprite;
        let row = held
            .iter()
            .find(|r| r.words[1] & 15 == KIND_SPRITE)
            .unwrap();
        assert_eq!(
            [f(row, 0), f(row, 1), f(row, 2), f(row, 3)],
            [size.x, size.y, pivot.x, pivot.y]
        );
        let (x, y, w, h) = match region {
            Region::Cell(c) => ((c as u32 % 2) * 2, (c as u32 / 2) * 2, 2, 2),
            Region::Rect {
                x,
                y,
                width,
                height,
            } => (x, y, width, height),
            Region::Layer { .. } => unreachable!("the samples name no layer: tests/layers.rs does"),
            Region::Picture { .. } => unreachable!("the samples name no picture: easel's tests do"),
        };
        let mut uv = [
            x as f32 / 4.,
            y as f32 / 4.,
            (x + w) as f32 / 4.,
            (y + h) as f32 / 4.,
        ];
        if flip[0] {
            uv.swap(0, 2)
        }
        if flip[1] {
            uv.swap(1, 3)
        }
        assert_eq!(
            [f(row, 4), f(row, 5), f(row, 6), f(row, 7)],
            uv,
            "region and flip affect sampling"
        );
        metadata(row, tint, layer, order, blend);
        let Shape {
            kind,
            fill,
            outline,
            layer,
            order,
            blend,
        } = shape;
        let row = held.iter().find(|r| r.words[1] & 15 >= 2).unwrap();
        let (id, bounds, params) = shape_geometry(kind);
        assert_eq!(row.words[1] & 15, id);
        for i in 0..4 {
            assert_eq!(f(row, i), bounds[i]);
            assert_eq!(f(row, i + 4), params[i]);
        }
        let Outline { width, colour } = outline.unwrap();
        assert_eq!(f(row, 8), width);
        assert_eq!(&row.bytes[40..44], &colour);
        metadata(row, fill, layer, order, blend);
        let Number {
            value,
            digits,
            zero_pad,
            decimals,
            percent,
            minutes_seconds,
            size,
            colour,
            layer,
            order,
            blend,
        } = number;
        assert_eq!(
            (value, digits, zero_pad, decimals, percent, minutes_seconds),
            if n == 0 {
                (-12, 4, false, 2, true, false)
            } else {
                (1256, 6, true, 1, false, true)
            }
        );
        let glyphs: Vec<_> = held
            .iter()
            .filter(|r| r.words[1] & 15 == KIND_DIGIT)
            .collect();
        let text: String = glyphs
            .iter()
            .rev()
            .map(|r| font::glyph_char((r.words[1] >> 8) as u8).unwrap())
            .collect();
        assert_eq!(
            text,
            if n == 0 { "-0.12%" } else { "002:05.6" },
            "format fields determine text"
        );
        for (col, row) in glyphs.iter().enumerate() {
            assert_eq!(f(row, 1), size * 7. / 8.);
            assert!((f(row, 0) - size * 5. / 8.).abs() < 1e-5);
            assert!(
                (f(row, 8) + (col + 1) as f32 * size * 6. / 8.).abs() < 1e-5,
                "columns grow left"
            );
            metadata(row, colour, layer, order, blend);
        }
    }
}
fn metadata(r: &Captured, colour: [u8; 4], layer: i16, order: Order, blend: Blend) {
    assert_eq!(r.words[0].to_le_bytes(), colour);
    assert_eq!((r.words[1] >> 16) as u16 as i16, layer);
    let class = match blend {
        Blend::Opaque => 0,
        Blend::Alpha => 1,
        Blend::Add => 2,
    };
    assert_eq!((r.words[1] >> 4) & 3, class);
    assert_eq!(r.sort >> 49, class as u64);
    match order {
        Order::Y => assert_eq!(r.words[1] & FLAG_ORDER_Y, FLAG_ORDER_Y),
        Order::Key(key) => assert_eq!(sort::decode_order(r.sort), Order::Key(key)),
    }
}
#[test]
fn every_field_changes_the_emitted_records_and_removal_removes_them() {
    check(false);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_ignored_sprite_fields_are_refused() {
    assert!(std::panic::catch_unwind(|| check(true)).is_err());
}

#[test]
fn shape_kind_fields_determine_geometry() {
    for kind in [
        ShapeKind::Circle { radius: 2. },
        ShapeKind::Ring {
            radius: 2.,
            width: 0.5,
        },
        ShapeKind::Arc {
            radius: 2.,
            width: 0.5,
            from: 1.,
            to: 3.,
        },
        ShapeKind::Box {
            half: Vec2::new(2., 3.),
            corner: 0.5,
        },
        ShapeKind::Line {
            to: Vec2::new(4., 2.),
            width: 0.5,
        },
        ShapeKind::Capsule {
            to: Vec2::new(4., 2.),
            radius: 0.5,
        },
    ] {
        let (_, _, p) = shape_geometry(kind);
        match kind {
            ShapeKind::Circle { radius } => assert_eq!(p, [radius, 0., 0., 0.]),
            ShapeKind::Ring { radius, width } => assert_eq!(p, [radius, width / 2., 0., 0.]),
            ShapeKind::Arc {
                radius,
                width,
                from,
                to,
            } => assert_eq!(p, [radius, width / 2., from, to]),
            ShapeKind::Box { half, corner } => assert_eq!(p, [half.x, half.y, corner, 0.]),
            ShapeKind::Line { to, width } => assert_eq!(p, [to.x, to.y, width / 2., 0.]),
            ShapeKind::Capsule { to, radius } => assert_eq!(p, [to.x, to.y, radius, 0.]),
        }
    }
}
