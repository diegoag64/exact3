use super::*;
#[test]
fn lending_example_copies_the_targets_current_velocity() {
    let mut sim = Sim::new::<GuideGame>(GuideArgs::default(), 1, Identity::default()).unwrap();
    sim.edit(|world| {
        let target = actor(world);
        world.require_mut::<Actor>(target).velocity = Vec2::new(3.0, 4.0);
        let follower = world.spawn((Actor {
            velocity: Vec2::ZERO,
            voice_started: Tick(0),
        },));
        follow_other_actors(world, target);
        assert_eq!(
            world.require::<Actor>(follower).velocity,
            Vec2::new(3.0, 4.0)
        );
    });
}
