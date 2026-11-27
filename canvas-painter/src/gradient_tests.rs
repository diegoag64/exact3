use super::*;

fn paint(g: &mut Definition) -> Gradient {
    g.paint(Matrix::IDENTITY, 1., &mut Allowance::unlimited())
        .unwrap()
}

#[test]
fn seeded_premultiplied_interpolation_does_not_match_canvas() {
    let mut g = Definition::new(Kind::Linear {
        from: [0., 0.],
        to: [1., 0.],
    });
    g.add(0., [1., 0., 0., 0.]);
    g.add(1., [0., 0., 1., 1.]);
    let expected = [0.25, 0., 0.25, 0.5];
    let check = |color| color == expected;
    assert!(check(paint(&mut g).sample(0, 0)));
    assert!(!check([0., 0., 0.5, 0.5]));
}

#[test]
fn duplicate_stop_order_and_mutation_preserve_earlier_draws() {
    let mut g = Definition::new(Kind::Linear {
        from: [0., 0.],
        to: [1., 0.],
    });
    let red = [1., 0., 0., 1.];
    let green = [0., 1., 0., 1.];
    g.add(0.5, red);
    let before = paint(&mut g);
    let same = paint(&mut g);
    assert!(Arc::ptr_eq(&before.stops, &same.stops));
    g.add(0.5, green);
    assert_eq!(paint(&mut g).sample(0, 0), green);
    assert_eq!(before.sample(0, 0), red);
}

#[test]
fn radial_paints_the_latest_circle_and_no_color_outside_the_cone() {
    let radial = Kind::Radial {
        from: [0., 0., 1.],
        to: [4., 0., 1.],
    };
    assert_eq!(radial.offset(1., 0.), Some(0.5));
    assert_eq!(radial.offset(1., 2.), None);
}

#[test]
fn seeded_global_alpha_scales_a_gradient_after_interpolation() {
    let mut g = Definition::new(Kind::Linear {
        from: [0., 0.],
        to: [2., 0.],
    });
    g.add(0., [1., 0., 0., 0.5]);
    g.add(1., [0., 0., 1., 1.]);
    let faint = g
        .paint(Matrix::IDENTITY, 0.25, &mut Allowance::unlimited())
        .unwrap();
    let check = |c: Rgba| c == [0.117_187_5, 0., 0.039_062_5, 0.156_25];
    assert!(check(faint.sample(0, 0)), "{:?}", faint.sample(0, 0));
    // Dropping the global alpha.
    assert!(!check(paint(&mut g).sample(0, 0)));
}
