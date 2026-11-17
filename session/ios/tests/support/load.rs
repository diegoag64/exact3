//! A warm open's wall-clock bound at the machine's load. What a warm open must not do (compile,
//! create or boot a device) is asserted by cause; the time bound only catches a slow path the
//! causes miss. The open is processor work on shared cores, so its bound scales by how far the
//! one-minute run queue exceeds the cores, and every reading carries the load it was taken at.
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Load {
    pub one_minute: f64,
    pub cores: f64,
}

fn sysctl(name: &str) -> String {
    let output = Command::new("/usr/sbin/sysctl")
        .args(["-n", name])
        .output()
        .unwrap();
    assert!(output.status.success(), "sysctl {name} refused");
    String::from_utf8(output.stdout).unwrap()
}

/// The machine's one-minute load average and its core count.
pub fn load() -> Load {
    let averages = sysctl("vm.loadavg");
    let one_minute = averages
        .trim_matches(|c: char| c == '{' || c == '}' || c.is_whitespace())
        .split_whitespace()
        .next()
        .and_then(|w| w.parse().ok())
        .unwrap_or_else(|| panic!("vm.loadavg is not `{{ a b c }}`: {averages}"));
    let cores = sysctl("hw.ncpu").trim().parse().unwrap();
    Load { one_minute, cores }
}

/// The base bound, held where the cores are not oversubscribed and scaled where they are.
pub fn bound_ms(base_ms: u128, load: Load) -> u128 {
    (base_ms as f64 * (load.one_minute / load.cores).max(1.0)).ceil() as u128
}

#[test]
fn the_bound_holds_on_idle_cores_and_scales_with_oversubscription() {
    let idle = Load {
        one_minute: 8.0,
        cores: 18.0,
    };
    assert_eq!(bound_ms(3000, idle), 3000);
    // The hourly tier's reading: 3,118 ms at a load over 100 on 18 cores.
    let loaded = Load {
        one_minute: 100.0,
        cores: 18.0,
    };
    assert_eq!(bound_ms(3000, loaded), 16_667);
    assert!(3118 < bound_ms(3000, loaded) && 3118 > bound_ms(3000, idle));
    let now = load();
    assert!(now.one_minute >= 0.0 && now.cores >= 1.0, "{now:?}");
}
