use super::{authored::*, *};
use exact_game_collide::Collider;

pub type BodyDef = BodyDefinition<V, Spin, Mass>;
pub type JointDef = JointDefinition<V>;

fn body_row(w: &World, entity: Entity) -> Result<Rigid, StepError> {
    w.get::<Rigid>(entity)
        .map(|body| *body)
        .ok_or(StepError::Invalid("body root"))
}

fn motion(code: u8) -> Result<Motion, StepError> {
    match code {
        MotionKind::STATIC => Ok(Motion::Static),
        MotionKind::KINEMATIC => Ok(Motion::Kinematic),
        MotionKind::DYNAMIC => Ok(Motion::Dynamic),
        _ => Err(StepError::Invalid("motion kind")),
    }
}

fn root_state(w: &World, entity: Entity) -> Result<Body, StepError> {
    let rigid = body_row(w, entity)?;
    valid(rigid.motion_kind == MotionKind::DYNAMIC, "dynamic body")?;
    read_body(w, entity)
}

fn validate_shape(
    w: &World,
    shape: BodyShape,
    motion: Motion,
) -> Result<(BodyShape, Geometry), StepError> {
    let shape = BodyShape {
        pose: rigid_pose(shape.pose).map_err(|_| StepError::Invalid("shape pose"))?,
        ..shape
    };
    let geometry = shape_geometry(w, shape, motion)?;
    let reach = geometry.reach(V::ZERO);
    valid(
        reach.is_finite() && (position(shape.pose).length() + reach).is_finite(),
        "shape reach",
    )?;
    Ok((shape, geometry))
}

fn mass_properties(
    parts: &[(BodyShape, Geometry)],
    motion: Motion,
    policy: BodyMass<Mass>,
) -> Result<Mass, StepError> {
    let mass = match policy {
        BodyMass::Density(density) => {
            valid(density.is_finite() && density > 0., "body density")?;
            automatic_mass(parts, density)?
        }
        BodyMass::Explicit(mass) => mass,
    };
    validate_mass(mass, motion)?;
    Ok(mass)
}

fn put_shape(w: &mut World, part: Entity, shape: BodyShape) {
    let (collider, reference) = shape.rows();
    w.insert(part, Transform(shape.pose));
    w.insert(part, collider);
    if let Some(reference) = reference {
        w.insert(part, reference);
    } else {
        w.remove::<ShapeRef>(part);
    }
}

/// Create a rigid root and its ordered collider parts after validating the assembly.
pub fn spawn_body(w: &mut World, def: BodyDef, shapes: &[BodyShape]) -> Result<Entity, StepError> {
    valid(
        <Physics as Tier>::initialised(w),
        "physics resources not set",
    )?;
    valid(!shapes.is_empty(), "body shapes")?;
    let pose = rigid_pose(def.pose)?;
    let velocity = velocity(def.linear_velocity, def.angular_velocity)?;
    let first_target = match def.motion {
        Motion::Kinematic if velocity != Velocity::default() => Some(kinematic::next_pose(
            w,
            pose,
            Prescription::Velocity {
                linear: def.linear_velocity,
                angular: def.angular_velocity,
            },
        )?),
        Motion::Static => {
            valid(velocity == Velocity::default(), "static initial velocity")?;
            None
        }
        _ => None,
    };
    valid(
        def.material.friction.is_finite()
            && def.material.friction >= 0.
            && (0.0..=1.).contains(&def.material.restitution),
        "body material",
    )?;
    valid(
        def.gravity_scale.is_finite()
            && [def.linear_damping, def.angular_damping]
                .into_iter()
                .all(|value| value.is_finite() && value >= 0.),
        "body coefficients",
    )?;
    let parts = shapes
        .iter()
        .map(|&shape| validate_shape(w, shape, def.motion))
        .collect::<Result<Vec<_>, _>>()?;
    let mass = mass_properties(&parts, def.motion, def.mass)?;
    let root = w.spawn((Transform(pose),));
    set(
        w,
        root,
        Rigid {
            motion_kind: def.motion as u8,
            ccd_mode: def.ccd_mode() | (u8::from(!def.sleep_allowed) * NO_SLEEP),
            reserved: [0; 2],
            gravity_scale: def.gravity_scale,
            linear_damping: def.linear_damping,
            angular_damping: def.angular_damping,
        },
    );
    set(w, root, mass);
    if let Some(target) = first_target {
        kinematic::put_target(w, root, pose, target);
        set(w, root, Velocity::default());
    } else {
        set(w, root, velocity);
    }
    for (shape, _) in parts {
        let part = w.spawn((def.material,));
        put_shape(w, part, shape);
        w.set_parent(part, Some(root)).expect("new child and root");
    }
    Ok(root)
}

fn current_shape(w: &World, entity: Entity) -> Option<BodyShape> {
    let collider = *w.get::<Collider>(entity)?;
    let mut pose = w
        .get::<Transform>(entity)
        .map_or(Pose::IDENTITY, |row| row.0);
    pose.translation += pose.rotation.rotate(collider.offset);
    let source = w
        .get::<ShapeRef>(entity)
        .map_or_else(|| collider.shape.into(), |reference| (*reference).into());
    Some(BodyShape {
        source,
        pose,
        layers: collider.on,
        touches: collider.touches,
        sensor: collider.sensor,
    })
}

/// Ordered collider parts of an authored body.
pub fn body_parts(w: &World, root: Entity) -> impl Iterator<Item = Entity> + '_ {
    w.children(root).filter(|&entity| w.has::<Collider>(entity))
}

/// Replace a part in place and give the assembly's resulting mass policy.
pub fn replace_shape(
    w: &mut World,
    root: Entity,
    ordinal: usize,
    replacement: BodyShape,
    policy: BodyMass<Mass>,
) -> Result<(), StepError> {
    let kind = motion(body_row(w, root)?.motion_kind)?;
    valid(
        !w.has::<Collider>(root),
        "shape replacement requires authored parts",
    )?;
    let mut edited = None;
    let parts = body_parts(w, root)
        .enumerate()
        .map(|(i, part)| {
            let old = current_shape(w, part).expect("body part");
            let shape = if i == ordinal {
                edited = Some((part, old));
                replacement
            } else {
                old
            };
            validate_shape(w, shape, kind)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (part, old) = edited.ok_or(StepError::Invalid("body part"))?;
    let shape = parts[ordinal].0;
    let mass = mass_properties(&parts, kind, policy)?;
    let old_mass = read::<Mass>(w, root);
    if shape != old {
        put_shape(w, part, shape);
    }
    if mass != old_mass {
        set(w, root, mass);
    }
    if shape != old || mass != old_mass {
        wake(w, root);
    }
    Ok(())
}

/// Change motion kind at the current accepted pose.
pub fn set_motion(w: &mut World, root: Entity, motion: Motion) -> Result<(), StepError> {
    let mut rigid = body_row(w, root)?;
    if rigid.motion_kind == motion as u8 {
        return Ok(());
    }
    let mass = effective_mass(w, root, motion)?.unwrap_or_else(|| read::<Mass>(w, root));
    validate_mass(mass, motion)?;
    for part in owned(w, root) {
        if let Some(shape) = current_shape(w, part) {
            shape_geometry(w, shape, motion)?;
        }
    }
    rigid.motion_kind = motion as u8;
    set(w, root, rigid);
    let target = read::<KinematicTarget>(w, root);
    if target.active != 0 {
        w.insert(root, KinematicTarget::default());
    }
    if read::<Velocity>(w, root) != Velocity::default() {
        set(w, root, Velocity::default());
    }
    if read::<Forces>(w, root) != Forces::default() {
        set(w, root, Forces::default());
    }
    Ok(())
}

/// The root and every entity it owns, however deep, as the step walks them:
/// a descendant that is not itself a rigid root.
fn owned(w: &World, root: Entity) -> Vec<Entity> {
    let (mut walk, mut out) = (vec![root], Vec::new());
    while let Some(part) = walk.pop() {
        out.push(part);
        walk.extend(w.children(part).filter(|&child| !w.has::<Rigid>(child)));
    }
    out
}

/// Remove a body and its children. The next step removes incident constraints.
pub fn remove_body(w: &mut World, root: Entity) -> Result<(), StepError> {
    body_row(w, root)?;
    w.despawn(root);
    Ok(())
}

fn wake(w: &mut World, root: Entity) {
    let mut v = read::<Velocity>(w, root);
    if v.flags != 0 || v.quiet_ticks != 0 {
        v.flags = 0;
        v.quiet_ticks = 0;
        set(w, root, v);
    }
}

/// Accumulate a force for the next accepted step. A point is in world space.
pub fn apply_force(
    w: &mut World,
    root: Entity,
    force: V,
    point: Option<V>,
) -> Result<(), StepError> {
    let body = root_state(w, root)?;
    let force = finite_vector(force)?;
    let torque = point.map_or(Ok(Spin::default()), |p| {
        Ok(moment(finite_vector(p)? - body.p, force))
    })?;
    add_force(w, root, body, force, torque)
}

/// Accumulate a torque for the next accepted step.
pub fn apply_torque(w: &mut World, root: Entity, torque: Spin) -> Result<(), StepError> {
    let body = root_state(w, root)?;
    add_force(w, root, body, V::ZERO, torque)
}

fn add_force(
    w: &mut World,
    root: Entity,
    body: Body,
    force: V,
    torque: Spin,
) -> Result<(), StepError> {
    let torque = finite_spin(torque)?;
    if force == V::ZERO && torque == Spin::default() {
        return Ok(());
    }
    let accumulated = forces(
        force_vector(body.force) + force,
        force_spin(body.force) + torque,
    )?;
    set(w, root, accumulated);
    wake(w, root);
    Ok(())
}

/// Change velocity by an impulse at the centre or at a world point.
pub fn apply_impulse(
    w: &mut World,
    root: Entity,
    impulse: V,
    point: Option<V>,
) -> Result<(), StepError> {
    let body = root_state(w, root)?;
    let impulse = finite_vector(impulse)?;
    let angular = point.map_or(Ok(Spin::default()), |point| {
        finite_spin(moment(finite_vector(point)? - body.p, impulse))
    })?;
    if impulse == V::ZERO {
        return Ok(());
    }
    let next = velocity(
        body.v + impulse * body.mass.inv_mass,
        body.spin + angular_response(&body, angular),
    )?;
    set(w, root, next);
    Ok(())
}

/// A body's mass properties as a game reads them: the mass, the centre of
/// mass in the root's frame and the central inertia, each infinite where its
/// inverse is zero (a locked axis, or a static or kinematic row without one).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MassProperties<C, I> {
    pub mass: f32,
    pub centre: C,
    pub inertia: I,
}

/// The mass properties the step gives a root: its mass row, or for a
/// dynamic root without one, its parts' density mass.
pub fn mass_properties_of(
    w: &World,
    root: Entity,
) -> Result<MassProperties<V, Inertia>, StepError> {
    let kind = motion(body_row(w, root)?.motion_kind)?;
    let mass = effective_mass(w, root, kind)?.unwrap_or_else(|| read::<Mass>(w, root));
    let reciprocal = |inverse: f32| {
        if inverse > 0. {
            inverse.recip()
        } else {
            f32::INFINITY
        }
    };
    Ok(MassProperties {
        mass: reciprocal(mass.inv_mass),
        centre: local_centre(mass),
        inertia: inertia(mass)?,
    })
}

/// Whether a root is asleep.
pub fn is_asleep(w: &World, root: Entity) -> Result<bool, StepError> {
    body_row(w, root)?;
    Ok(read::<Velocity>(w, root).flags & FLAG_ASLEEP != 0)
}

/// Sets a root's linear and angular damping, each finite and nonnegative. A
/// change wakes the root's island at the next step; writing the damping it
/// has changes nothing.
pub fn set_damping(
    w: &mut World,
    root: Entity,
    linear: f32,
    angular: f32,
) -> Result<(), StepError> {
    let mut rigid = body_row(w, root)?;
    valid(
        [linear, angular]
            .into_iter()
            .all(|value| value.is_finite() && value >= 0.),
        "body coefficients",
    )?;
    if (rigid.linear_damping, rigid.angular_damping) != (linear, angular) {
        rigid.linear_damping = linear;
        rigid.angular_damping = angular;
        set(w, root, rigid);
    }
    Ok(())
}

/// The rigid root a collider belongs to: the collider itself or the nearest
/// ancestor with a rigid row; none for a collider on no body or no longer
/// alive. A contact or an impact names colliders; this names their bodies.
pub fn body_of(w: &World, collider: Entity) -> Option<Entity> {
    let mut at = collider;
    while w.alive(at) && !w.has::<Rigid>(at) {
        at = w.parent(at)?;
    }
    w.has::<Rigid>(at).then_some(at)
}

/// Spawns a joint entity holding `def`'s row, after checking both endpoints
/// are distinct rigid roots and every coefficient is one the step accepts.
pub fn spawn_joint(w: &mut World, def: JointDef) -> Result<Entity, StepError> {
    valid(
        <Physics as Tier>::initialised(w),
        "physics resources not set",
    )?;
    let [a, b] = def.endpoints;
    body_row(w, a)?;
    body_row(w, b)?;
    let endpoints = def.endpoints.map(EntityKey::from_entity);
    Pair::new(endpoints[0], endpoints[1])?;
    let config = *w.resource::<PhysicsConfig>();
    let h = config.dt / config.substeps as f32;
    joint_coefficients(h, def.rest_length, def.hertz, def.damping_ratio)?;
    let row = joint_row(
        endpoints,
        def.anchors,
        def.rest_length,
        def.hertz,
        def.damping_ratio,
    )?;
    let entity = w.spawn(());
    set(w, entity, row);
    Ok(entity)
}

/// Gives every collider a rigid root owns, the root itself and parts however
/// deep, rolling resistance `arm` (LLP 1188 D2). Refuses a world registered
/// without `register_rolling`, an entity that is not a root, a root with no
/// collider, and a negative or non-finite arm. Writing the arm a part already
/// rolls with, a missing row's zero included, changes nothing.
pub fn set_rolling_resistance(w: &mut World, root: Entity, arm: f32) -> Result<(), StepError> {
    body_row(w, root)?;
    valid(
        w.capability::<Physics>().rolling,
        "rolling resistance requires register_rolling",
    )?;
    let arm = check_finite(arm)?;
    valid(arm >= 0., "rolling resistance")?;
    let mut parts = owned(w, root);
    parts.retain(|&part| w.has::<Collider>(part));
    valid(!parts.is_empty(), "body parts")?;
    for part in parts {
        if read::<RollingResistance>(w, part).arm != arm {
            w.insert(part, RollingResistance { arm });
        }
    }
    Ok(())
}
