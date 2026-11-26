//! Scalar particle arithmetic, written once for Rust and WGSL (LLP 1183.010 E5).
// WGSL has no Rust constant paths; these literals carry their shared f32 type.
#![allow(clippy::approx_constant)]
use exact_game_math::{cos, exp, powf as pow, sin, sqrt};

exact_game_math::shader_fns! {
    use exact_game_core::sampling;
    use exact_game_math::mix;

    /// Low word of subtraction, without overflowing checked Rust arithmetic.
    fn fx_sub(a: u32, b: u32) -> u32 {
        if a >= b {
            return a - b;
        }
        return (4294967295u32 - b) + a + 1u32;
    }
    /// Low word of multiplication; every intermediate fits a word.
    fn fx_mul(a: u32, b: u32) -> u32 {
        let low = (a & 65535u32) * (b & 65535u32);
        let cross = (((a >> 16u32) * (b & 65535u32)) & 65535u32)
            + (((b >> 16u32) * (a & 65535u32)) & 65535u32)
            + (low >> 16u32);
        return (low & 65535u32) | ((cross & 65535u32) << 16u32);
    }
    /// A fixed integer avalanche; no stream or host state participates.
    fn fx_mix(word: u32) -> u32 {
        let a = fx_mul(word ^ (word >> 16u32), 2146121005u32);
        let b = fx_mul(a ^ (a >> 15u32), 2221713035u32);
        return b ^ (b >> 16u32);
    }
    fn fx_draw(seed: u32, slot: u32, birth: u32, channel: u32) -> u32 {
        return fx_mix(
            seed ^ fx_mix(slot ^ 2654435769u32) ^ fx_mix(birth) ^ fx_mix(channel ^ 2246822507u32),
        );
    }
    fn fx_fraction(word: u32) -> f32 {
        return f32(word >> 8u32) / 16777216.0f32;
    }
    fn fx_admit(draw: u32, density: u32) -> bool {
        return (draw >> 16u32) < density;
    }
    /// Nine-byte division: period is positive and below 2^24. Quotient is its low word.
    fn fx_div(hi: u32, lo: u32, phase: u32, period: u32, quotient: bool) -> u32 {
        let a = hi >> 24u32;
        let b = ((a % period) << 8u32) | ((hi >> 16u32) & 255u32);
        let c = ((b % period) << 8u32) | ((hi >> 8u32) & 255u32);
        let d = ((c % period) << 8u32) | (hi & 255u32);
        let e = ((d % period) << 8u32) | (lo >> 24u32);
        let f = ((e % period) << 8u32) | ((lo >> 16u32) & 255u32);
        let g = ((f % period) << 8u32) | ((lo >> 8u32) & 255u32);
        let h = ((g % period) << 8u32) | (lo & 255u32);
        let i = ((h % period) << 8u32) | phase;
        if quotient {
            return ((f / period) << 24u32)
                | ((g / period) << 16u32)
                | ((h / period) << 8u32)
                | (i / period);
        }
        return i % period;
    }
    /// Slot offset for m evenly spaced births per q steps, grouped into a period.
    fn fx_offset(slot: u32, q: u32, m: u32) -> u32 {
        return (slot / m) * q + ((slot % m) * q) / m;
    }
    /// The age or birth count; 0xffffffff means a future or stopped birth.
    fn fx_slot(
        tlo: u32,
        thi: u32,
        phase: u32,
        slo: u32,
        shi: u32,
        start_phase: u32,
        ulo: u32,
        uhi: u32,
        ended: bool,
        offset: u32,
        period: u32,
        burst: bool,
        quotient: bool,
    ) -> u32 {
        if !exact_track_started(tlo, thi, slo, shi) {
            return 4294967295u32;
        }
        let low = fx_sub(tlo, slo);
        let high = thi - shi - u32(select(0.0f32, 1.0f32, tlo < slo));
        if high == 0u32 && low == 0u32 && phase < start_phase {
            return 4294967295u32;
        }
        let borrow = u32(select(0.0f32, 1.0f32, phase < start_phase));
        let dl = fx_sub(low, borrow);
        let dh = high - u32(select(0.0f32, 1.0f32, low < borrow));
        let dp = (phase + 256u32 - start_phase) & 255u32;
        if dh == 0u32 && dl <= (offset >> 8u32) && (dl < (offset >> 8u32) || dp < (offset & 255u32)) {
            return 4294967295u32;
        }
        let rem = fx_div(dh, dl, dp, period, false);
        let age = (rem + period - offset) % period;
        if burst && (dh != 0u32 || dl > (period >> 8u32) || dl * 256u32 + dp >= period) {
            return 4294967295u32;
        }
        // The birth is the displayed tick and phase minus its small age.
        let phase_borrow = u32(select(0.0f32, 1.0f32, phase < (age & 255u32)));
        let back = (age >> 8u32) + phase_borrow;
        let blo = fx_sub(tlo, back);
        let bhi = thi - u32(select(0.0f32, 1.0f32, tlo < back));
        if ended && exact_track_started(blo, bhi, ulo, uhi) {
            return 4294967295u32;
        }
        if quotient {
            if burst {
                return 0u32;
            }
            return fx_sub(
                fx_div(dh, dl, dp, period, true),
                u32(select(0.0f32, 1.0f32, rem < offset)),
            );
        }
        return age;
    }
    /// Velocity's integral; the series avoids cancellation through x = 1.
    fn fx_a(drag: f32, age: f32) -> f32 {
        let x = drag * age;
        if x < 1.0f32 {
            let s8 = 1.0f32 / 362880.0f32 - x * 1.0f32 / 3628800.0f32;
            let s7 = 1.0f32 / 40320.0f32 - x * s8;
            let s6 = 1.0f32 / 5040.0f32 - x * s7;
            let s5 = 1.0f32 / 720.0f32 - x * s6;
            let s4 = 1.0f32 / 120.0f32 - x * s5;
            let s3 = 1.0f32 / 24.0f32 - x * s4;
            let s2 = 1.0f32 / 6.0f32 - x * s3;
            let s1 = 1.0f32 / 2.0f32 - x * s2;
            return age * (1.0f32 - x * s1);
        }
        return (1.0f32 - exp(-x)) / drag;
    }
    fn fx_b(drag: f32, age: f32) -> f32 {
        let x = drag * age;
        if x < 1.0f32 {
            let s8 = 1.0f32 / 3628800.0f32 - x * 1.0f32 / 39916800.0f32;
            let s7 = 1.0f32 / 362880.0f32 - x * s8;
            let s6 = 1.0f32 / 40320.0f32 - x * s7;
            let s5 = 1.0f32 / 5040.0f32 - x * s6;
            let s4 = 1.0f32 / 720.0f32 - x * s5;
            let s3 = 1.0f32 / 120.0f32 - x * s4;
            let s2 = 1.0f32 / 24.0f32 - x * s3;
            let s1 = 1.0f32 / 6.0f32 - x * s2;
            return age * age * (0.5f32 - x * s1);
        }
        return (age - fx_a(drag, age)) / drag;
    }
    fn fx_motion(origin: f32, velocity: f32, gravity: f32, drag: f32, age: f32) -> f32 {
        return origin + velocity * fx_a(drag, age) + gravity * fx_b(drag, age);
    }
    fn fx_velocity(velocity: f32, gravity: f32, drag: f32, age: f32) -> f32 {
        return velocity * exp(-drag * age) + gravity * fx_a(drag, age);
    }
    fn fx_life(life: f32, jitter: f32, word: u32) -> f32 {
        return life + jitter * fx_fraction(word);
    }
    /// Shape component: point 0, sphere/disc 1, cone/wedge 2, box 3. Axis is 0..2.
    fn fx_origin(
        shape: u32,
        axis: u32,
        dimensions: u32,
        x: f32,
        y: f32,
        z: f32,
        r0: f32,
        r1: f32,
        r2: f32,
    ) -> f32 {
        if shape == 0u32 || (dimensions == 2u32 && axis == 2u32) {
            return 0.0f32;
        }
        if shape == 3u32 {
            if axis == 0u32 {
                return (r0 * 2.0f32 - 1.0f32) * x;
            }
            if axis == 1u32 {
                return (r1 * 2.0f32 - 1.0f32) * y;
            }
            return (r2 * 2.0f32 - 1.0f32) * z;
        }
        let angle = r0 * 6.2831855f32;
        if shape == 1u32 {
            if dimensions == 2u32 {
                let radius = sqrt(r1) * x;
                if axis == 0u32 {
                    return cos(angle) * radius;
                }
                return sin(angle) * radius;
            }
            let height = r1 * 2.0f32 - 1.0f32;
            let radius = pow(r2, 0.33333334f32) * x;
            if axis == 1u32 {
                return height * radius;
            }
            let side = sqrt(max(0.0f32, 1.0f32 - height * height)) * radius;
            if axis == 0u32 {
                return cos(angle) * side;
            }
            return sin(angle) * side;
        }
        let along = pow(r2, select(0.33333334f32, 0.5f32, dimensions == 2u32));
        if axis == 1u32 {
            return along * y;
        }
        if dimensions == 2u32 {
            return (r0 * 2.0f32 - 1.0f32) * x * along;
        }
        let radius = sqrt(r1) * x * along;
        if axis == 0u32 {
            return cos(angle) * radius;
        }
        return sin(angle) * radius;
    }
    fn fx_direction(axis: u32, dimensions: u32, spread: f32, r0: f32, r1: f32) -> f32 {
        if dimensions == 2u32 {
            let angle = (r0 * 2.0f32 - 1.0f32) * spread;
            if axis == 0u32 {
                return sin(angle);
            }
            if axis == 1u32 {
                return cos(angle);
            }
            return 0.0f32;
        }
        let height = 1.0f32 - r0 * (1.0f32 - cos(spread));
        if axis == 1u32 {
            return height;
        }
        let radius = sqrt(max(0.0f32, 1.0f32 - height * height));
        let angle = r1 * 6.2831855f32;
        if axis == 0u32 {
            return cos(angle) * radius;
        }
        return sin(angle) * radius;
    }
    fn fx_frame(first: u32, frames: u32, fraction: f32) -> u32 {
        return first + u32(min(f32(frames - 1u32), max(0.0f32, fraction) * f32(frames)));
    }
    /// Initial velocity, including its addressed draws, shared by both evaluators.
    fn fx_initial(
        seed: u32,
        slot: u32,
        birth: u32,
        axis: u32,
        dimensions: u32,
        spread: f32,
        low: f32,
        high: f32,
    ) -> f32 {
        let speed = exact_lerp(low, high, fx_fraction(fx_draw(seed, slot, birth, 7u32)));
        return fx_direction(
            axis,
            dimensions,
            spread,
            fx_fraction(fx_draw(seed, slot, birth, 5u32)),
            fx_fraction(fx_draw(seed, slot, birth, 6u32)),
        ) * speed;
    }
    /// Origin and motion are composed here; extent reaches no speed, size or force.
    fn fx_place(
        seed: u32,
        slot: u32,
        birth: u32,
        axis: u32,
        dimensions: u32,
        shape: u32,
        x: f32,
        y: f32,
        z: f32,
        extent: f32,
        initial: f32,
        gravity: f32,
        drag: f32,
        seconds: f32,
    ) -> f32 {
        let origin = fx_origin(
            shape,
            axis,
            dimensions,
            x,
            y,
            z,
            fx_fraction(fx_draw(seed, slot, birth, 2u32)),
            fx_fraction(fx_draw(seed, slot, birth, 3u32)),
            fx_fraction(fx_draw(seed, slot, birth, 4u32)),
        ) * extent;
        return fx_motion(origin, initial, gravity, drag, seconds);
    }
    fn fx_tint_channel(a: u32, b: u32) -> u32 {
        return (a * b + 127u32) / 255u32;
    }
    fn fx_tint(colour: u32, tint: u32) -> u32 {
        return fx_tint_channel(colour & 255u32, tint & 255u32)
            | (fx_tint_channel((colour >> 8u32) & 255u32, (tint >> 8u32) & 255u32) << 8u32)
            | (fx_tint_channel((colour >> 16u32) & 255u32, (tint >> 16u32) & 255u32) << 16u32)
            | (fx_tint_channel(colour >> 24u32, tint >> 24u32) << 24u32);
    }
}
