//! Optional XR_FB_display_refresh_rate support for the Vulkan host.
use super::{log, xr, Headset};

type Session = xr::Session<xr::Vulkan>;

impl Headset {
    /// Prefer this rate on each session begin. Unsupported preferences leave
    /// the runtime in control. Read StereoFrame::display_hz for the result.
    pub fn prefer_refresh_rate(&mut self, hz: f32) -> Result<(), &'static str> {
        self.preferred_hz = Some(valid(hz).ok_or("expected a finite positive display rate")?);
        Ok(())
    }
}

pub(super) fn valid(hz: f32) -> Option<f32> {
    (hz.is_finite() && hz > 0.0).then_some(hz)
}

fn advertised(rates: &[f32], preferred: f32) -> Option<f32> {
    rates
        .iter()
        .copied()
        .filter_map(valid)
        .find(|r| (*r - preferred).abs() < 0.1)
}

pub(super) fn current(session: &Session) -> Option<f32> {
    session.instance().exts().fb_display_refresh_rate.as_ref()?;
    valid(session.get_display_refresh_rate().ok()?)
}

pub(super) fn request(session: &Session, preferred: Option<f32>) {
    let Some(hz) = preferred else { return };
    if session.instance().exts().fb_display_refresh_rate.is_none() {
        log(false, "Display refresh control unavailable");
        return;
    }
    match session.enumerate_display_refresh_rates() {
        Ok(rates) => match advertised(&rates, hz) {
            Some(rate) => {
                if let Err(e) = session.request_display_refresh_rate(rate) {
                    log(false, &format!("Request for {rate} Hz failed: {e}"));
                }
            }
            None => log(false, &format!("{hz} Hz unavailable among {rates:?}")),
        },
        Err(e) => log(false, &format!("Cannot enumerate display rates: {e}")),
    }
}

#[test]
fn asks_for_an_advertised_value_or_leaves_the_runtime_alone() {
    let rates = [f32::NAN, 72., 89.99, 120.];
    assert_eq!(advertised(&rates, 90.), Some(89.99));
    assert_eq!(advertised(&rates, 80.), None);
    assert_eq!(advertised(&[], 90.), None);
    for hz in [f32::NAN, f32::INFINITY, 0., -1.] {
        assert_eq!(valid(hz), None);
    }
}
