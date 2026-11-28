//! Packed device rows and contiguous writes from retained staging storage.
use super::*;

fn stage(p: &mut Palettes, slot: usize, model: usize, instance: Option<usize>) {
    let m = &p.models[model];
    let Some(record) = &m.record else { return };
    let rows = instance.map_or(&m.rest, |i| {
        &p.instances[i].as_ref().expect("live instance").rows
    });
    let nodes = record.view().node_count() as usize;
    let count = m.nodes.len() + rows.len() - nodes;
    let start = slot * p.draw_stride as usize * 48;
    let end = start + count * 48;
    bytes::encode_into(
        m.nodes
            .iter()
            .map(|&n| &rows[n as usize])
            .chain(&rows[nodes..]),
        &mut p.staged[start..end],
    );
    if start == end {
        return;
    }
    if let Some(last) = p.runs.last_mut().filter(|last| last.1 == start as u64) {
        last.1 = end as u64;
    } else {
        p.runs.push((start as u64, end as u64));
    }
}

pub(super) fn frame(p: &mut Palettes, at: &FrameAt, out: &mut FrameData<'_>) {
    let time = (at.tick, at.phase);
    let n = p
        .views
        .iter()
        .position(|v| v.id == at.view)
        .unwrap_or_else(|| {
            p.views.push(View {
                id: at.view,
                dirty: Vec::new(),
                marked: vec![false; p.instances.len()],
                weights: 0,
                drawn: Vec::new(),
            });
            p.views.len() - 1
        });
    let fresh = out.fresh() || p.views[n].weights != p.weight_revision;
    if fresh {
        p.views[n].weights = 0;
        for i in 0..p.instances.len() {
            if p.instances[i]
                .as_ref()
                .is_some_and(|s| s.scope.is_none_or(|id| id == at.view))
            {
                p.views[n].marked.resize(p.instances.len(), false);
                if !p.views[n].marked[i] {
                    p.views[n].marked[i] = true;
                    let at = p.views[n].dirty.binary_search(&i).unwrap_err();
                    p.views[n].dirty.insert(at, i);
                }
            }
        }
    }
    for at_playing in (0..p.playing.len()).rev() {
        let i = p.playing[at_playing];
        if p.instances[i]
            .as_ref()
            .is_some_and(|s| s.scope.is_none_or(|id| id == at.view))
        {
            p.evaluate(i, time);
        }
    }
    let mut pending = std::mem::take(&mut p.views[n].dirty);
    p.runs.clear();
    p.views[n].drawn.resize(p.instances.len(), None);
    for i in pending.drain(..) {
        if p.instances[i]
            .as_ref()
            .is_none_or(|s| s.scope.is_some_and(|id| id != at.view))
        {
            p.views[n].marked[i] = false;
            continue;
        }
        p.evaluate(i, time);
        p.views[n].marked[i] = false;
        let instance = p.instances[i].as_ref().expect("live instance");
        let key = Some((instance.revision, instance.sampled.map_or(0, |s| s.1)));
        let drawn = &mut p.views[n].drawn[i];
        if drawn.is_some() && *drawn != key {
            out.moving();
        }
        let write = fresh || *drawn != key;
        *drawn = key;
        if write {
            stage(p, i, instance.model, Some(i));
        }
    }
    p.views[n].dirty = pending;
    if p.views[n].weights != p.weight_revision {
        for model in 0..p.models.len() {
            stage(p, p.capacity as usize + model, model, None);
        }
        out.write(13, 0, &p.weights);
        #[cfg(debug_assertions)]
        {
            p.work.bytes += p.weights.len() as u64;
        }
        p.views[n].weights = p.weight_revision;
    }
    for &(start, end) in &p.runs {
        out.write(12, start, &p.staged[start as usize..end as usize]);
        #[cfg(debug_assertions)]
        {
            p.work.written += (end - start) / 48;
            p.work.bytes += end - start;
        }
    }
}
