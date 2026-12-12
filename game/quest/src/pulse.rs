/// One vibration a game asked for (`xr`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pulse {
    /// 0 left, 1 right.
    pub hand: usize,
    /// 0–1.
    pub amplitude: f32,
    /// Its length, at most a second.
    pub seconds: f32,
    /// Hz; 0 for the controller's own.
    pub frequency: f32,
}

impl Pulse {
    /// `{"xr":{"hand":"left","amplitude":0.4,"seconds":0.02,"frequency":0}}`,
    /// its members in any order; each number clamped to its range, and a
    /// missing or non-finite one 0 (a missing hand: none).
    pub(crate) fn parse(request: &str) -> Option<Pulse> {
        let after = |key: &str| -> Option<&str> {
            let at = request.find(&format!("\"{key}\""))? + key.len() + 2;
            Some(request[at..].trim_start().strip_prefix(':')?.trim_start())
        };
        let number = |key: &str| -> f32 {
            after(key)
                .map(|v| {
                    v.find(|c: char| {
                        !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
                    })
                    .map_or(v, |end| &v[..end])
                })
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(0.0)
        };
        let hand = after("hand")?;
        let hand = if hand.starts_with("\"left\"") {
            0
        } else if hand.starts_with("\"right\"") {
            1
        } else {
            return None;
        };
        Some(Pulse {
            hand,
            amplitude: number("amplitude").clamp(0.0, 1.0),
            seconds: number("seconds").clamp(0.0, 1.0),
            frequency: number("frequency").clamp(0.0, 1000.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Pulse;

    #[test]
    fn pulses_route_to_one_hand_and_clamp_to_device_limits() {
        let p =
            Pulse::parse(r#"{"xr":{"hand":"left","amplitude":0.4,"seconds":0.018,"frequency":0}}"#)
                .unwrap();
        assert_eq!(
            p,
            Pulse {
                hand: 0,
                amplitude: 0.4,
                seconds: 0.018,
                frequency: 0.0
            }
        );
        let p =
            Pulse::parse(r#"{"xr":{"frequency":160,"seconds":2,"amplitude":3,"hand":"right"}}"#)
                .unwrap();
        assert_eq!(
            p,
            Pulse {
                hand: 1,
                amplitude: 1.0,
                seconds: 1.0,
                frequency: 160.0
            }
        );
        assert!(Pulse::parse(r#"{"xr":{"hand":"both","amplitude":0.4}}"#).is_none());
        assert!(Pulse::parse(r#"{"xr":{"amplitude":0.4}}"#).is_none());
        let p = Pulse::parse(r#"{"xr":{"hand":"right","amplitude":NaN}}"#).unwrap();
        assert_eq!(p.amplitude, 0.0);
    }
}
