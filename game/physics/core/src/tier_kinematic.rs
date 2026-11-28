use super::{authored::*, *};

pub type KinematicMotion = Prescription<V, Spin>;

pub(super) fn next_pose(
    w: &World,
    current: Pose,
    command: KinematicMotion,
) -> Result<Pose, StepError> {
    let next = match command {
        Prescription::Pose(pose) => pose,
        Prescription::Velocity { linear, angular } => {
            let dt = w
                .try_resource::<PhysicsConfig>()
                .ok_or(StepError::Invalid("physics resources not set"))?
                .dt;
            valid(dt.is_finite() && dt > 0., "dt")?;
            let linear = finite_vector(linear)?;
            let angular = finite_spin(angular)?;
            integrate_prescription(current, linear, angular, dt)?
        }
    };
    rigid_pose(next)
}

/// Prescribe the next kinematic pose or one tick of world-space velocity.
pub fn move_kinematic(
    w: &mut World,
    entity: Entity,
    command: KinematicMotion,
) -> Result<(), StepError> {
    valid(
        w.get::<Rigid>(entity)
            .is_some_and(|body| body.motion_kind == MotionKind::KINEMATIC)
            && w.parent(entity).is_none(),
        "kinematic root",
    )?;
    let current = rigid_pose(
        w.get::<Transform>(entity)
            .ok_or(StepError::Invalid("missing rigid pose"))?
            .0,
    )?;
    let pose = next_pose(w, current, command)?;
    put_target(w, entity, current, pose);
    Ok(())
}

/// Writes the saved command a raw write of the same pose would write, so the
/// typed call and the raw row are one route: the step validates either.
pub(super) fn put_target(w: &mut World, entity: Entity, _current: Pose, pose: Pose) {
    let next = KinematicTarget { pose, active: 1 };
    if w.get::<KinematicTarget>(entity)
        .is_none_or(|old| *old != next)
    {
        w.insert(entity, next);
    }
}

/// Step once and report dynamic roots pushed by the requested movers: each
/// direct contact with a positive normal impulse in any substep, and each
/// swept impact.
pub fn step_with_pushes(
    w: &mut World,
    watched: &[Entity],
) -> Result<(StepReport, Vec<KinematicPush>), StepError> {
    let mut movers = Vec::new();
    for &entity in watched {
        let Some(target) = w
            .get::<KinematicTarget>(entity)
            .filter(|row| row.active == 1)
        else {
            continue;
        };
        if w.get::<Transform>(entity).is_some_and(|pose| {
            position(pose.0) != position(target.pose) || pose.0.rotation != target.pose.rotation
        }) {
            movers.push(EntityKey::from_entity(entity));
        }
    }
    sort_unique(&mut movers);
    if movers.is_empty() {
        return Ok((step(w)?, Vec::new()));
    }
    w.capability_mut::<Physics>().state.2.pushes = Some(Vec::new());
    let report = step(w);
    let pushed = w.capability_mut::<Physics>().state.2.pushes.take();
    let report = report?;
    let (index, _, _) = &w.capability::<Physics>().state;
    let mut pushes = Vec::new();
    let mut inspect = |low, high| {
        let Some((low, high)) = index.body(low).zip(index.body(high)) else {
            return;
        };
        for (a, b) in [(low, high), (high, low)] {
            if b.body.dynamic() && movers.binary_search(&a.body.id).is_ok() {
                pushes.push(KinematicPush {
                    mover: a.body.id,
                    body: b.body.id,
                });
            }
        }
    };
    for key in pushed.unwrap_or_default() {
        inspect(key.low, key.high);
    }
    for impact in w.resource::<Impacts>().as_slice() {
        if impact.impulse > 0. {
            inspect(impact.low, impact.high);
        }
    }
    sort_unique(&mut pushes);
    Ok((report, pushes))
}
