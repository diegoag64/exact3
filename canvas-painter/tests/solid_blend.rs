//! Every solid colour and alpha a page can set, filled source-over through
//! the adapter, stores as the browser's 8-bit premultiplied source-over
//! does: over a transparent destination in every channel, and over opaque
//! and translucent destinations in every colour channel for a hundred
//! layers. The library's suite keeps the named points and their seeds.
use exact_canvas::list::{Op, Writer};
use exact_canvas_painter::canvas_list;
use exact_gpu_painter::{Ink, PainterCommand};

/// The ink the adapter draws for a rectangle filled with `c` at global
/// alpha `a8 / 255`.
fn ink(c: [u8; 3], a8: u32) -> Ink {
    let mut w = Writer::new();
    let [r, g, b] = c.map(f64::from);
    w.op(Op::FillColor, &[r, g, b, 1.]);
    w.op(Op::GlobalAlpha, &[f64::from(a8) / 255.]);
    w.op(Op::FillRect, &[0., 0., 4., 4.]);
    let list = canvas_list(&[&w.finish()], [4, 4]).expect("a solid fill");
    let mut inks = list.0.into_iter().filter_map(|c| match c {
        PainterCommand::Draw { ink, .. } => Some(ink),
        _ => None,
    });
    match (inks.next(), inks.next()) {
        (Some(ink), None) => ink,
        (None, None) if a8 == 0 => Ink::Solid([0.; 4]),
        _ => panic!("expected one draw for {c:?} at {a8}"),
    }
}

/// What the painter stores for a source-over draw of `ink` over `d`, as
/// its blends compute it: each draw `s × Fs ± d × Fd`, rounded to 8 bits.
fn stored(ink: &Ink, d: [u8; 4]) -> [u8; 4] {
    let round = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let d = d.map(|v| f32::from(v) / 255.);
    match ink {
        Ink::Solid(s) => std::array::from_fn(|i| round(s[i] + d[i] * (1. - s[3]))),
        Ink::Floored(c) if c[3] < 255 => {
            let k = f32::from(c[3]) / 256.;
            let e = (0.5 - 1. / 512.) / 255.;
            let once: [u8; 3] = std::array::from_fn(|i| round(d[i] * (1. - k) - e));
            let a = f32::from(c[3]) / 255.;
            std::array::from_fn(|i| match i {
                3 => round(a + d[3] * (1. - a)),
                _ => once[i].saturating_add(c[i]),
            })
        }
        Ink::Floored(c) => *c,
        Ink::Shaded(_) => unreachable!(),
    }
}

/// The browser's 8-bit premultiplied colour and source-over.
fn browser(c: [u8; 3], a8: u32, d: [u8; 4]) -> [u8; 4] {
    let premultiplied = |c: u8| {
        let p = u32::from(c) * a8 + 128;
        (p + (p >> 8)) >> 8
    };
    let s = [
        premultiplied(c[0]),
        premultiplied(c[1]),
        premultiplied(c[2]),
        a8,
    ];
    std::array::from_fn(|i| (s[i] + ((u32::from(d[i]) * (256 - a8)) >> 8)) as u8)
}

#[test]
fn every_solid_colour_and_alpha_stores_as_the_browser() {
    for a8 in 0..=255u32 {
        for c in 0..=255u8 {
            let colour = [c, 255 - c, c / 3];
            let got = stored(&ink(colour, a8), [0; 4]);
            assert_eq!(got, browser(colour, a8, [0; 4]), "{colour:?} at {a8}");
        }
    }
}

#[test]
fn a_hundred_translucent_layers_store_as_the_browser_in_every_colour_channel() {
    for a8 in 1..255u32 {
        for (c, g, ga) in [
            (0u8, 100u8, 255u8),
            (255, 40, 90),
            (37, 0, 3),
            (200, 250, 255),
        ] {
            let premultiplied = ((u32::from(g) * u32::from(ga) + 127) / 255) as u8;
            let ink = ink([c, c, c], a8);
            let (mut ours, mut theirs) = (
                [premultiplied, premultiplied, 0, ga],
                [premultiplied, premultiplied, 0, ga],
            );
            for _ in 0..100 {
                ours = stored(&ink, ours);
                theirs = browser([c, c, c], a8, theirs);
                assert_eq!(ours[..3], theirs[..3], "{c} over {g},{ga} at {a8}");
            }
        }
    }
}
