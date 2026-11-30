//! Bit-exact canonical projection of virtualized [`Collection`] state (LLP 1196 D1a).
use super::*;
use crate::canonical::CanonicalEncoder;
use std::collections::BTreeMap;

impl Collection {
    /// Destructure every field of [`Collection`] without `..`.
    ///
    /// Projects `Window` (`offset`, `visible`, `overscan`, `segments`), scroll geometry,
    /// mounted row slots, and nested pin validity/contents while normalizing cross-session
    /// `PIN_EPOCH` numbering.
    pub(crate) fn canonical(
        &self,
        enc: &mut CanonicalEncoder,
        visit_map: &BTreeMap<u64, u64>,
        opaque: &mut Vec<&'static str>,
        boundary_violations: &mut Vec<&'static str>,
    ) {
        let Collection {
            around,
            preview,
            pending_drops,
            incoming,
            hidden,
            instant,
            view,
            axis,
            region,
            index,
            estimated_height,
            sizing,
            bootstrap_rows,
            declared_port,
            items,
            keys,
            dups,
            string_keys,
            mounted,
            any_awaiting,
            spacers,
            children,
            revision,
            data_generation,
            next_epoch,
            zero_heights,
            geometry,
            correction,
            follow_end,
            smooth,
            edge_handlers,
            reorderable,
            edge_armed,
            edge_fired,
            start_owed,
            pending,
            parent,
            nested,
            inner,
            inner_pins,
            kept,
            manual,
            restored,
            restored_at,
            target,
            scrolling,
            animating,
            view_offset,
            port_unknown,
            request,
            into_view_status,
            covered,
            start_offset,
            reach,
            keep,
            at_end,
            opens_at_end,
            end_travel,
            end_sent,
            reuse,
        } = self;

        // Excluded monotonic / raw-id / derived fields:
        // `view`, `children`, `revision`, `data_generation`, `next_epoch`, `parent`, `inner`,
        // `reuse`, `sizing`, `request` (counters/ViewIds normalized via structural state below).
        let _ = (
            view,
            children,
            revision,
            data_generation,
            next_epoch,
            parent,
            inner,
            reuse,
            sizing,
            request,
        );

        enc.tag(b"COL");
        enc.items += 1;
        enc.str(&format!("{around:?}"));
        enc.bool(preview.is_some());
        if preview.is_some() {
            enc.str(&format!("{preview:?}"));
        }
        enc.u64(pending_drops.len() as u64);
        enc.bool(incoming.is_some());
        enc.bool(hidden.is_some());
        if let Some(h) = hidden {
            enc.str(h);
        }
        enc.bool(*instant);
        enc.u8(*axis as u8);
        enc.u32(region.0);
        enc.f64_bits(*estimated_height);
        enc.u64(*bootstrap_rows as u64);
        enc.bool(declared_port.is_some());
        if let Some(p) = declared_port {
            enc.f64_bits(*p);
        }

        // Items, keys, and duplicate map.
        enc.u64(items.len() as u64);
        for item in items.iter() {
            enc.value(item);
        }
        enc.u64(keys.len() as u64);
        for k in keys.iter() {
            enc.value(k);
        }
        enc.u64(dups.len() as u64);
        for (pos, dup) in dups {
            enc.u64(*pos as u64);
            enc.u32(*dup);
        }
        enc.bool(*string_keys);
        enc.bool(*any_awaiting);

        // Spacers (lengths only, no raw ViewIds).
        enc.u64(spacers.len() as u64);
        for (_, extent) in spacers {
            enc.f64_bits(*extent);
        }

        // Zero-height rows set.
        enc.u64(zero_heights.len() as u64);
        for zh in zero_heights {
            enc.str(zh);
        }

        // Geometry & Window (`offset`, `visible`, `overscan`, `segments`), plus focus/interaction
        // pins mapped to mounted logical row positions rather than raw `ViewId`s.
        let pin_pos = |target_view: Option<ViewId>| -> Option<usize> {
            let tv = target_view?;
            mounted.iter().find(|m| m.wrapper == tv).map(|m| m.position)
        };
        match geometry {
            None => enc.u8(0),
            Some(g) => {
                enc.u8(1);
                enc.f64_bits(g.offset);
                enc.f64_bits(g.port_main);
                enc.f64_bits(g.port_cross);
                enc.f64_bits(g.cross);
                enc.f64_bits(g.padding[0]);
                enc.f64_bits(g.padding[1]);
                let p0 = pin_pos(g.focus_view);
                let p1 = pin_pos(g.interaction_view);
                enc.bool(p0.is_some());
                if let Some(p) = p0 {
                    enc.u64(p as u64);
                }
                enc.bool(p1.is_some());
                if let Some(p) = p1 {
                    enc.u64(p as u64);
                }
                let k0 = p0.and_then(|pos| index.shared_key(pos));
                let k1 = p1.and_then(|pos| index.shared_key(pos));
                let pin_keys = [k0.map(|s| s.as_ref()), k1.map(|s| s.as_ref())];
                match index.window(g.offset, g.port_main, pin_keys) {
                    Ok(win) => {
                        enc.u8(1);
                        enc.f64_bits(win.offset);
                        enc.u64(win.visible.start as u64);
                        enc.u64(win.visible.end as u64);
                        enc.u64(win.overscan.start as u64);
                        enc.u64(win.overscan.end as u64);
                        enc.u64(win.segments.len() as u64);
                        for seg in &win.segments {
                            enc.u64(seg.start as u64);
                            enc.u64(seg.end as u64);
                        }
                    }
                    Err(_) => enc.u8(0),
                }
            }
        }

        // Nested pins: normalize cross-session `PIN_EPOCH` while preserving validity AND pin
        // contents (recomputed pin targets via `self.pins()`, mapped to logical positions).
        let live_pins = self.pins();
        let cached_valid = inner_pins
            .get()
            .is_some_and(|(at, _)| at == nest::PinEpoch::now());
        enc.bool(cached_valid);
        for p in live_pins {
            match pin_pos(p) {
                Some(pos) => {
                    enc.u8(1);
                    enc.u64(pos as u64);
                }
                None => {
                    enc.u8(u8::from(p.is_some()) * 2);
                }
            }
        }

        // Remaining behavioral collection fields.
        enc.bool(correction.is_some());
        if let Some(c) = correction {
            enc.str(&format!("{c:?}"));
        }
        enc.bool(*follow_end);
        enc.bool(*smooth);
        enc.bool(edge_handlers[0]);
        enc.bool(edge_handlers[1]);
        enc.bool(*reorderable);
        enc.bool(edge_armed[0]);
        enc.bool(edge_armed[1]);
        for fired in edge_fired {
            enc.bool(fired.is_some());
            if let Some(s) = fired {
                enc.str(s);
            }
        }
        enc.bool(*start_owed);
        enc.bool(*pending);
        enc.bool(*nested);
        enc.str(&format!("{kept:?}"));
        enc.bool(*manual);
        enc.bool(*restored);
        enc.bool(restored_at.is_some());
        if let Some((k, off)) = restored_at {
            enc.str(k);
            enc.f64_bits(*off);
        }
        enc.bool(target.is_some());
        if let Some(t) = target {
            enc.str(&format!("{t:?}"));
        }
        enc.bool(*scrolling);
        enc.bool(*animating);
        enc.bool(view_offset.is_some());
        if let Some(vo) = view_offset {
            enc.f64_bits(*vo);
        }
        enc.bool(*port_unknown);
        enc.bool(into_view_status.is_some());
        if let Some((k, st)) = into_view_status {
            enc.str(k);
            enc.str(&format!("{st:?}"));
        }
        enc.f64_bits(covered[0]);
        enc.f64_bits(covered[1]);
        enc.f64_bits(*start_offset);
        enc.str(&format!("{reach:?}"));
        enc.u64(keep.len() as u64);
        for k in keep {
            enc.str(k);
        }
        enc.bool(*at_end);
        enc.bool(*opens_at_end);
        enc.u8(*end_travel);
        enc.f64_bits(*end_sent);

        // Mounted rows (structural, without raw ViewIds or measurement epochs).
        enc.u64(mounted.len() as u64);
        for m in mounted {
            let Mounted {
                position,
                wrapper,
                epoch,
                token,
                preview_target,
                preview_hidden,
                undisplayed,
                published,
                row,
                awaiting,
                held,
            } = m;
            let _ = (wrapper, epoch, token);
            enc.items += 1;
            enc.u64(*position as u64);
            enc.bool(preview_target.is_some());
            if let Some(pt) = preview_target {
                enc.f64_bits(*pt);
            }
            enc.bool(*preview_hidden);
            enc.bool(*undisplayed);
            enc.u64(published.0 as u64);
            enc.u64(published.1 as u64);
            enc.bool(*awaiting);
            enc.bool(*held);
            crate::instance::canonical::encode_row(
                row,
                enc,
                visit_map,
                opaque,
                boundary_violations,
            );
        }
    }
}
