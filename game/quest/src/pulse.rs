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

// Only the flat pulse record crosses this compatibility boundary. Reject
// malformed numbers before parsing, including Rust-only spellings such as NaN.
fn number(value: &str) -> Option<f32> {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let integer = unsigned.split(['.', 'e', 'E']).next()?;
    if integer.is_empty()
        || !integer.bytes().all(|b| b.is_ascii_digit())
        || (integer.len() > 1 && integer.starts_with('0'))
    {
        return None;
    }
    if let Some((_, fraction)) = unsigned.split_once('.') {
        if !fraction.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            return None;
        }
    }
    value.parse::<f32>().ok().filter(|n| n.is_finite())
}

impl Pulse {
    pub(crate) fn parse(request: &str) -> Option<Pulse> {
        fn object(s: &str) -> Option<&str> {
            s.trim().strip_prefix('{')?.strip_suffix('}')
        }
        let (key, body) = object(request)?.split_once(':')?;
        if key.trim() != r#""xr""# {
            return None;
        }
        let (mut hand, mut amplitude, mut seconds, mut frequency) = (None, None, None, None);
        for field in object(body)?.split(',') {
            let (key, value) = field.split_once(':')?;
            let value = value.trim();
            match key.trim() {
                r#""hand""# if hand.is_none() => {
                    hand = Some(match value {
                        r#""left""# => 0,
                        r#""right""# => 1,
                        _ => return None,
                    })
                }
                r#""amplitude""# if amplitude.is_none() => amplitude = Some(number(value)?),
                r#""seconds""# if seconds.is_none() => seconds = Some(number(value)?),
                r#""frequency""# if frequency.is_none() => frequency = Some(number(value)?),
                _ => return None,
            }
        }
        Some(Self {
            hand: hand?,
            amplitude: amplitude?.clamp(0., 1.),
            seconds: seconds?.clamp(0., 1.),
            frequency: frequency.unwrap_or(0.).clamp(0., 1000.),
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
        let spaced = r#" { "xr" : { "seconds": 1e-2, "amplitude": 0.2, "hand": "left" } } "#;
        assert_eq!(Pulse::parse(spaced).unwrap().seconds, 0.01);
        for bad in [
            r#"{"sound":{"hand":"left","amplitude":1,"seconds":1}}"#,
            r#"{"xr":{"hand":"left","hand":"right","amplitude":1,"seconds":1}}"#,
            r#"{"xr":{"hand":"right"},"amplitude":1,"seconds":1}"#,
            r#"{"xr":{"hand":"right","amplitude":1,"seconds":1}} trailing"#,
            r#"{"xr":{"hand":"right","seconds":1}}"#,
        ] {
            assert!(Pulse::parse(bad).is_none(), "{bad}");
        }
        for bad in ["NaN", "+1", "1.", "01", "1junk", "1e999"] {
            assert!(Pulse::parse(&spaced.replace("0.2", bad)).is_none());
        }
    }
}
