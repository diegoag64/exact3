//! LLP 1187 §3 readings. Run each from the directory with the baked fixtures, one fresh
//! process a reading.
#[cfg(any(target_os = "android", target_os = "linux"))]
#[path = "reading/run.rs"]
mod reading;

fn main() {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    reading::run();
}
