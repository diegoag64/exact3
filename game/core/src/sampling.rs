//! What sampling a track means, once, for the CPU and the shader (LLP 1183.003 T5,
//! LLP 1183.008.004 G2 and G3): [`crate::Track::at`] runs this Rust, and a producer
//! that evaluates tracks in its shader includes [`crate::TRACK_WGSL`], the same
//! tokens.
//!
//! These are functions of words. A tick and a start are each two words, low then
//! high, so no difference of ticks wraps. A phase is in `0..=1`. A curve is its
//! data tag: Linear 0, EaseIn 1, EaseOut 2, EaseInOut 3, Step 4.
//!
//! [`exact_track_fraction`] gives how far along a track is: 0 or less is its value,
//! exactly; 1 or more its target, exactly; between, the fraction its curve eases.
//! [`exact_track_f32`] and [`exact_track_colour`] give a number's and a colour
//! word's value there ([`exact_game_math::mix`]).

exact_game_math::shader_fns! {
    use exact_game_math::mix;

    /// Whether a tick is at or after a start.
    fn exact_track_started(tick_lo: u32, tick_hi: u32, start_lo: u32, start_hi: u32) -> bool {
        return tick_hi > start_hi || (tick_hi == start_hi && tick_lo >= start_lo);
    }
    /// Whether a tick at or after a start is 2^32 ticks or more after it.
    fn exact_track_past(tick_lo: u32, tick_hi: u32, start_lo: u32, start_hi: u32) -> bool {
        let high = tick_hi - start_hi;
        return high > 1u32 || (high == 1u32 && tick_lo >= start_lo);
    }
    /// The ticks from a start to a tick neither before it nor past it.
    fn exact_track_ticks(tick_lo: u32, start_lo: u32) -> u32 {
        if tick_lo >= start_lo {
            return tick_lo - start_lo;
        }
        return 4294967295u32 - start_lo + tick_lo + 1u32;
    }
    /// A curve's easing of `t`; outside `0..=1` the polynomials continue and Step
    /// changes at one.
    fn exact_track_ease(curve: u32, t: f32) -> f32 {
        if curve == 1u32 {
            return t * t;
        }
        if curve == 2u32 {
            return t * (2.0f32 - t);
        }
        if curve == 3u32 {
            return t * t * (3.0f32 - 2.0f32 * t);
        }
        if curve == 4u32 {
            if t >= 1.0f32 {
                return 1.0f32;
            }
            return 0.0f32;
        }
        return t;
    }
    /// `whole * 65536 + part`, for `part` under 65536, as the nearest `f32`: two
    /// parts each exact, added once.
    fn exact_track_units(whole: u32, part: u32) -> f32 {
        return f32(whole & 4294967040u32) * 65536.0f32 + (f32(whole & 255u32) * 65536.0f32 + f32(part));
    }
    /// How far along a track is at a tick and a phase.
    fn exact_track_fraction(
        tick_lo: u32,
        tick_hi: u32,
        phase: f32,
        start_lo: u32,
        start_hi: u32,
        start_phase: u32,
        ticks: u32,
        curve: u32,
        full: bool,
    ) -> f32 {
        if !exact_track_started(tick_lo, tick_hi, start_lo, start_hi) {
            return 0.0f32;
        }
        if exact_track_past(tick_lo, tick_hi, start_lo, start_hi) {
            return 1.0f32;
        }
        let whole = exact_track_ticks(tick_lo, start_lo);
        let units = u32(phase * 65536.0f32);
        if whole > 4294967295u32 - (units >> 16u32) {
            return 1.0f32;
        }
        let moved = whole + (units >> 16u32);
        let part = units & 65535u32;
        if moved == 0u32 && part < start_phase {
            return 0.0f32;
        }
        if ticks == 0u32 {
            return 1.0f32;
        }
        // The units past the start's phase, carried into whole ticks.
        let shifted = part + 65536u32 - start_phase;
        let elapsed = moved - (1u32 - (shifted >> 16u32));
        if elapsed >= ticks {
            return 1.0f32;
        }
        let rest = shifted & 65535u32;
        if (elapsed == 0u32 && rest == 0u32) || curve == 4u32 {
            return 0.0f32;
        }
        // From the phase's 1/65536 units, or from the caller's phase in full.
        let units_t = exact_track_units(elapsed, rest) / (f32(ticks) * 65536.0f32);
        let full_t = (f32(whole) + phase - f32(start_phase) / 65536.0f32) / f32(ticks);
        let t = select(units_t, full_t, full);
        if t >= 1.0f32 {
            return 1.0f32;
        }
        return t;
    }
    /// A number track's value at a fraction from [`exact_track_fraction`].
    fn exact_track_f32(value: f32, goal: f32, fraction: f32, curve: u32) -> f32 {
        if fraction <= 0.0f32 {
            return value;
        }
        if fraction >= 1.0f32 {
            return goal;
        }
        return exact_lerp(value, goal, exact_track_ease(curve, fraction));
    }
    /// A colour track's word at a fraction from [`exact_track_fraction`].
    fn exact_track_colour(value: u32, goal: u32, fraction: f32, curve: u32) -> u32 {
        if fraction <= 0.0f32 {
            return value;
        }
        if fraction >= 1.0f32 {
            return goal;
        }
        return exact_colour(value, goal, exact_track_ease(curve, fraction));
    }
}
