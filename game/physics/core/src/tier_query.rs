use super::{authored::Physics, geometry::query_shapes::*, *};
use exact_game_physics_core::query::{
    geometry::{Witness, Work},
    request::{retain, Request},
};

/// Answer at most budget hits from the world as it stands, writing nothing.
pub fn query(
    w: &World,
    request: Query,
    filter: QueryFilter,
    budget: usize,
) -> Result<Vec<QueryHit>, StepError> {
    run(w, request, filter, budget, &mut Work::default(), false)
}

/// Return the nearest eligible hit on a ray within its maximum distance.
pub fn ray_first(
    w: &World,
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
    filter: QueryFilter,
) -> Result<Option<QueryHit>, StepError> {
    let ray = Query::Ray {
        origin,
        direction,
        max_distance,
    };
    Ok(query(w, ray, filter, 1)?.pop())
}

#[cfg(all(debug_assertions, not(doctest), not(doc)))]
/// A query with the work it did, for tools: whether it read a retained index
/// or every row is not saved, so a tick cannot read it.
pub fn query_counted(
    sim: &mut exact_game_core::Sim,
    request: Query,
    filter: QueryFilter,
    budget: usize,
) -> Result<(Vec<QueryHit>, QueryWork), StepError> {
    sim.edit(|w| query_counted_in(w, request, filter, budget))
}

#[cfg(all(debug_assertions, not(doctest), not(doc)))]
pub(crate) fn query_counted_in(
    w: &World,
    request: Query,
    filter: QueryFilter,
    budget: usize,
) -> Result<(Vec<QueryHit>, QueryWork), StepError> {
    let mut work = Work::default();
    let hits = run(w, request, filter, budget, &mut work, false)?;
    Ok((hits, work.counts))
}

/// Reads the index the last accepted step left and, beside it, the rows
/// edited since, the movers an impulse carried outside their leaves, and no
/// removed row; with no current index, every row. Nothing is written, so the
/// next step, save and report are those of a world that did not ask. `full`
/// is the cost law's seed: it reads every row as if no index were current.
fn run(
    w: &World,
    request: Query,
    filter: QueryFilter,
    budget: usize,
    work: &mut Work,
    full: bool,
) -> Result<Vec<QueryHit>, StepError> {
    valid(
        <Physics as Tier>::initialised(w),
        "physics resources not set",
    )?;
    step::admit(w)?;
    let request = Request::new(request, PLANAR_QUERY, |source, pose| {
        cast_shape(w, source, pose)
    })?;
    if budget == 0 || filter.layers == 0 {
        return Ok(Vec::new());
    }
    let cap = w.capability::<Physics>();
    let index = &cap.state.0;
    let current = !full && !cap.reopened && index.since.is_some();
    let (edited, read) = index.query_read(w, &cap.key, current)?;
    let mut hits = Vec::new();
    #[cfg(all(debug_assertions, not(doctest), not(doc)))]
    {
        work.counts.refreshed += read.len() as u64;
    }
    if current {
        // A step leaves every proxy but an awake mover inside its leaf.
        let mut outlying = Vec::new();
        for &id in &index.movers {
            #[cfg(all(debug_assertions, not(doctest), not(doc)))]
            {
                work.counts.movers += 1;
            }
            if let Some(p) = index.get(id).filter(|p| p.collider.is_some()) {
                if edited.binary_search(&id).is_err() && !p.bound.contains(&p.resting_bound(0.)) {
                    outlying.push(id);
                }
            }
        }
        sort(&mut outlying);
        query_leaves(index, w, request.bounds, |id| {
            if edited.binary_search(&id).is_err() && outlying.binary_search(&id).is_err() {
                if let Some(p) = index.get(id) {
                    visit(p, &request, filter, budget, &mut hits, work);
                }
            }
        });
        for id in outlying {
            visit(
                index.get(id).unwrap(),
                &request,
                filter,
                budget,
                &mut hits,
                work,
            );
        }
    }
    for p in &read {
        visit(p, &request, filter, budget, &mut hits, work);
    }
    Ok(hits)
}

fn visit(
    p: &Proxy,
    request: &Request,
    filter: QueryFilter,
    budget: usize,
    hits: &mut Vec<QueryHit>,
    work: &mut Work,
) {
    #[cfg(all(debug_assertions, not(doctest), not(doc)))]
    {
        work.counts.candidates += 1;
    }
    let Some(collider) = p.collider else { return };
    if collider.on & filter.layers == 0
        || collider.sensor && !filter.include_sensors
        || filter
            .except
            .is_some_and(|id| id == p.id || id == p.body.id)
    {
        return;
    }
    let mut best: Option<Witness> = None;
    query_parts(p, request.bounds, |part| {
        if let Some(hit) = request.against(&part, work) {
            if best.is_none_or(|best| hit.travel < best.travel) {
                best = Some(hit);
            }
        }
    });
    if let Some(best) = best {
        retain(hits, request.hit(p.id, p.body.id, best), budget);
    }
}

#[cfg(test)]
#[path = "../tests/shared/index_queries.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/shared/query_twins.rs"]
mod twins;

#[cfg(test)]
#[path = "../tests/shared/answer_oracle.rs"]
mod oracle;
