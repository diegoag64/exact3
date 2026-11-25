//! A game's kept saves checked by its typed game implementation (LLP 1183.008.012 G6).
//! This is a test harness: no native binary could select a game's Rust type without
//! linking that game. A game's tests supply its fixtures, drives and pinned results.
#![forbid(unsafe_code)]
use exact_game_core::{data::LoadReport, Content, Game, Sim};

/// One kept release save, its expected load report, and its continued world hash.
#[derive(Clone)]
pub struct Fixture<'a> {
    pub save: &'a [u8],
    pub report: LoadReport,
    pub drive: fn(&mut Sim),
    pub hash: u64,
}
/// Loads every kept save, checks its report and drive, then saves and reloads.
/// Refuses a continued identity without a fixture, a changed report or hash,
/// and any step run again after saving under the build's identity.
pub fn check<G: Game>(fixtures: &[Fixture<'_>], source: Option<&Content>) -> Result<(), String> {
    let identities = fixtures
        .iter()
        .map(|f| Sim::identity_of(f.save))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    for identity in G::registration().continued_identities() {
        if !identities.contains(&identity) {
            return Err(format!("continued identity {identity:?} has no kept save; add a fixture with its drive and hash"));
        }
    }
    for (fixture, saved) in fixtures.iter().zip(identities) {
        let ordinary = match source {
            Some(source) => Sim::load_with::<G>(fixture.save, source),
            None => Sim::load::<G>(fixture.save),
        }
        .map_err(|e| format!("ordinary load refused: {e}"))?;
        let (mut sim, report) =
            Sim::load_reported_with::<G>(fixture.save, source).map_err(|e| e.to_string())?;
        if ordinary.save() != sim.save() || ordinary.hash() != sim.hash() {
            return Err("ordinary and reported loads differ before the drive; repair the ordinary preparation".into());
        }
        if report != fixture.report {
            return Err(format!(
                "load report differs: {report:?}; check the declared steps and kept report"
            ));
        }
        (fixture.drive)(&mut sim);
        if sim.hash() != fixture.hash {
            return Err(format!(
                "continued hash is {:016x}, expected {:016x}; check the drive and steps",
                sim.hash(),
                fixture.hash
            ));
        }
        let resaved = sim.save();
        let target = G::registration()
            .continuation_target(saved)
            .unwrap_or(saved);
        if Sim::identity_of(&resaved).map_err(|e| e.to_string())? != target {
            return Err(format!(
                "resaved identity differs from {target:?}; save under the build identity"
            ));
        }
        let (again, report) =
            Sim::load_reported_with::<G>(&resaved, source).map_err(|e| e.to_string())?;
        if again.hash() != fixture.hash || report.records.iter().any(|r| r.migrated != 0) {
            return Err(
                "resaved world changes or runs a step again; save under the build identity".into(),
            );
        }
    }
    Ok(())
}
