use super::*;

type Rigid = RigidBody3D;
type Joint = Joint3D;
type Speed = Velocity3D;
type Tier = Physics3D;

fn spin(w: &mut World, e: Entity, value: f32) {
    let mut v = *w.require::<Speed>(e);
    v.angular[2] = value;
    set(w, e, v);
}

#[path = "../../../core/tests/shared/swept_cases.rs"]
mod scenarios;

/// A unit sphere with rotation locked around Z has contact inverse mass
/// diag(1, 2) in the XZ tangent plane. The incoming slip is (1, 1).
#[test]
fn a_slow_impact_leaves_no_slip_on_an_anisotropic_body() {
    let mut sim = scene();
    let e = sim.edit(|w| {
        scenarios::configure(w, 0.05);
        let floor = floor(w);
        let e = scenarios::mover(w, [0., 1.01], circle(1.), [1., -0.5]);
        let mut v = *w.require::<Speed>(e);
        v.linear[2] = 1.;
        set(w, e, v);
        set(
            w,
            e,
            MassProps3D {
                inv_mass: 1.,
                inv_inertia: [1., 1., 0., 0., 0., 0.],
                ..Default::default()
            },
        );
        for b in [floor, e] {
            w.insert(
                b,
                Material {
                    friction: 10.,
                    restitution: 0.,
                },
            );
        }
        e
    });
    sim.step(1);
    let v = sim.world().require::<Speed>(e);
    let slip = (v.linear[0] + v.angular[2]).hypot(v.linear[2] - v.angular[0]);
    let impacts = sim.world().resource::<Impacts>().as_slice().len();
    println!("residual tangent speed {slip}, impacts {impacts}");
    assert!(impacts > 0 && slip <= 1e-3 && v.linear[1] >= -1e-3);
}
