//! Bit-exact canonical projection of [`Tree`] and mounted component instances (LLP 1196 D1a).
use super::*;
use crate::canonical::CanonicalEncoder;
use std::collections::BTreeMap;

impl Tree {
    /// Exhaustively destructure [`Tree`] and all descendant instances without `..`.
    pub(crate) fn canonical(
        &self,
        enc: &mut CanonicalEncoder,
        visit_map: &BTreeMap<u64, u64>,
        opaque: &mut Vec<&'static str>,
        boundary_violations: &mut Vec<&'static str>,
    ) {
        let Tree {
            has_collections,
            children,
            last_roots,
            seen,
            last_work,
        } = self;
        // `last_roots` holds raw ViewIds mirrored by `children`; `seen` is a derived input-dirty
        // cache; `last_work` is diagnostic counters.
        let _ = (last_roots, seen, last_work);
        enc.tag(b"TREE");
        enc.bool(*has_collections);
        encode_children(children, enc, visit_map, opaque, boundary_violations);
    }
}

fn encode_children(
    children: &[Child],
    enc: &mut CanonicalEncoder,
    visit_map: &BTreeMap<u64, u64>,
    opaque: &mut Vec<&'static str>,
    boundary_violations: &mut Vec<&'static str>,
) {
    enc.u64(children.len() as u64);
    for child in children {
        match child {
            Child::Node(node) => {
                enc.u8(0);
                encode_node(node, enc, visit_map, opaque, boundary_violations);
            }
            Child::Region(region) => {
                enc.u8(1);
                encode_region(region, enc, visit_map, opaque, boundary_violations);
            }
        }
    }
}

fn encode_node(
    n: &NodeInst,
    enc: &mut CanonicalEncoder,
    visit_map: &BTreeMap<u64, u64>,
    opaque: &mut Vec<&'static str>,
    boundary_violations: &mut Vec<&'static str>,
) {
    let NodeInst {
        node,
        view,
        last,
        children,
        last_children,
        rare,
        tuple,
        themed,
        colour_moved,
        around,
    } = n;
    // `view` and `last_children` are raw ViewIds; `themed`/`colour_moved`/`around` are derived
    // update-dirty bookkeeping.
    let _ = (view, last_children, themed, colour_moved, around);
    enc.items += 1;
    enc.u32(node.0);
    enc.u32(*tuple);
    enc.u64(last.len() as u64);
    for slot in last.iter() {
        encode_value_renaming_visit(slot.as_ref(), enc, visit_map);
    }
    match rare.as_deref() {
        None => enc.u8(0),
        Some(r) => {
            enc.u8(1);
            if let Some(col) = n.collection() {
                enc.u8(1);
                col.canonical(enc, visit_map, opaque, boundary_violations);
            } else {
                enc.u8(0);
            }
            let _ = r;
        }
    }
    encode_children(children, enc, visit_map, opaque, boundary_violations);
}

fn encode_region(
    r: &RegionInst,
    enc: &mut CanonicalEncoder,
    visit_map: &BTreeMap<u64, u64>,
    opaque: &mut Vec<&'static str>,
    boundary_violations: &mut Vec<&'static str>,
) {
    let RegionInst {
        region,
        active,
        subject,
    } = r;
    // `subject` is a memo of the last keyed list; the active arms/rows determine behavior.
    let _ = subject;
    enc.items += 1;
    enc.u32(region.0);
    match active {
        Active::Arm { arm, frame, roots } => {
            enc.u8(0);
            enc.bool(arm.is_some());
            if let Some(a) = arm {
                enc.u64(*a as u64);
            }
            let ArmFrame { bound, row, region } = frame;
            let _ = region;
            enc.opt_value(bound.as_ref());
            encode_row_slots(row.as_ref(), enc);
            encode_children(roots, enc, visit_map, opaque, boundary_violations);
        }
        Active::Rows { rows, lookup } => {
            let _ = lookup;
            enc.u8(1);
            enc.u64(rows.len() as u64);
            for row in rows {
                encode_row(row, enc, visit_map, opaque, boundary_violations);
            }
        }
    }
}

pub(super) fn encode_row(
    row: &Row,
    enc: &mut CanonicalEncoder,
    visit_map: &BTreeMap<u64, u64>,
    opaque: &mut Vec<&'static str>,
    boundary_violations: &mut Vec<&'static str>,
) {
    let Row {
        key,
        dup,
        allocated,
        frame,
        roots,
        slots,
    } = row;
    let _ = allocated;
    enc.items += 1;
    encode_key_renaming_visit(key, enc, visit_map);
    enc.u32(*dup);
    let crate::vm::Frame {
        item,
        index,
        bound,
        row: frame_row,
        region,
        key: frame_key,
    } = frame;
    let _ = region;
    encode_value_renaming_visit(item.as_ref(), enc, visit_map);
    enc.bool(index.is_some());
    if let Some(i) = index {
        enc.u64(*i as u64);
    }
    enc.opt_value(bound.as_ref());
    encode_row_slots(frame_row.as_ref(), enc);
    enc.bool(frame_key.is_some());
    if let Some(fk) = frame_key {
        encode_key_renaming_visit(fk, enc, visit_map);
    }
    encode_row_slots(slots.as_ref(), enc);
    encode_children(roots, enc, visit_map, opaque, boundary_violations);
}

fn encode_row_slots(slots: Option<&RowSlots>, enc: &mut CanonicalEncoder) {
    match slots {
        None => enc.u8(0),
        Some(rs) => {
            enc.u8(1);
            let map = rs.borrow();
            enc.u64(map.len() as u64);
            for (slot_id, value) in map.iter() {
                enc.u32(*slot_id);
                enc.value(value);
            }
        }
    }
}

fn encode_key_renaming_visit(
    key: &Value,
    enc: &mut CanonicalEncoder,
    visit_map: &BTreeMap<u64, u64>,
) {
    if let Value::Number(n) = key {
        if n.is_finite() && *n >= 1.0 && n.fract() == 0.0 {
            if let Some(&mapped) = visit_map.get(&(*n as u64)) {
                enc.u8(0xF0);
                enc.u64(mapped);
                return;
            }
        }
    }
    enc.value(key);
}

fn encode_value_renaming_visit(
    v: Option<&Value>,
    enc: &mut CanonicalEncoder,
    visit_map: &BTreeMap<u64, u64>,
) {
    match v {
        None => enc.u8(0),
        Some(v) => {
            enc.u8(1);
            if !visit_map.is_empty() {
                // Router Entry record shape: (id: number, name: string, url: string, tab: string, params, fragment).
                if let Value::Record(fields) = v {
                    if fields.len() == 6 {
                        if let (
                            Value::Number(id),
                            exact_plan::str_value!(),
                            exact_plan::str_value!(),
                            exact_plan::str_value!(),
                        ) = (&fields[0], &fields[1], &fields[2], &fields[3])
                        {
                            if id.is_finite() && *id >= 1.0 && id.fract() == 0.0 {
                                if let Some(&mapped) = visit_map.get(&(*id as u64)) {
                                    enc.u8(0xF1);
                                    enc.u64(mapped);
                                    for field in &fields[1..] {
                                        enc.value(field);
                                    }
                                    return;
                                }
                            }
                        }
                    }
                }
                if let Some(s) = v.as_str() {
                    if let Some(&mapped) = s.parse::<u64>().ok().and_then(|id| visit_map.get(&id)) {
                        enc.u8(0xF2);
                        enc.u64(mapped);
                        return;
                    }
                }
            }
            enc.value(v);
        }
    }
}
