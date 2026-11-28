//! Shared segment arithmetic expands at both readers without copying named keys.
macro_rules! interpolated {
    ($kind:expr, $a:expr, $b:expr, $pos:expr, $start:expr, $seed:expr) => {{
        let span = f64::from($b.tick - $a.tick);
        let s = ($pos - $start) as f64 / (span * 65536.0);
        let value = match $a.interp {
            Interp::Cubic { .. } if seeded!($seed, CubicIgnoresTangents) => {
                mix($kind, $a.value, $b.value, s * s * (3.0 - 2.0 * s))
            }
            Interp::Cubic { out, into } => {
                let v = eval(&power($kind, $a.value, $b.value, (out, into), span), s);
                let v = [v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32];
                match $kind {
                    Kind::Rotation => Quat::unpack(v).normalize().pack(),
                    _ => v,
                }
            }
            _ => mix($kind, $a.value, $b.value, s),
        };
        (value, false)
    }};
}
