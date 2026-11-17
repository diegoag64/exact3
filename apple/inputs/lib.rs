//! The catalogue of an app with a list or a timer (LLP 1172.006 E8, E12): the session, its
//! transport and the entries a list's scroll reports and the session clock's wake call. An app
//! with neither links the session or transport catalogue, which carries none of these entries,
//! so not even whole-program optimisation of its archive sees them.
pub mod entries;
#[cfg(test)]
mod tests;
#[path = "../transport/carrier.rs"]
pub mod transport;
