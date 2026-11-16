//! The receipt's claims: two facts of LLP 1172.024 V4 decided over the walk's states, and
//! the other five stated unknown, each with the obligation that would decide it.
use crate::replay::Reached;
use crate::walk::{Input, Walk};
use crate::{Options, Seed};
use exact_session_verify_api::{Claim, Counterexample, Evidence, Fact};

/// A declared route: its name, and the URL that opens it from launch.
pub struct Route {
    pub name: String,
    pub url: String,
}

/// The value each route parameter takes: the walk does not vary data.
pub const PARAMETER: &str = "1";
/// A URL no route declares, which opens the not-found route.
pub const UNMATCHED: &str = "/no-declared-route";

/// Replays a path in a fresh session.
pub type Replay<'a> = &'a dyn Fn(&[Input]) -> Result<Reached, String>;
/// A state: the inputs that reach it and its key.
type At<'a> = (&'a [Input], u64);

/// Makes a false claim at a state, or an unknown one when its counterexample does not replay.
struct Refute<'a> {
    walk: &'a Walk,
    replay: Replay<'a>,
    misplaced: bool,
}

const RUNNER: &str =
    "the hostless engine's runner is the one a host runs (LLP 1172.024 §1.2 item 3)";

pub fn claims(walk: &Walk, routes: &[Route], replay: Replay, options: &Options) -> Vec<Claim> {
    let seeded = |s| options.seed == Some(s);
    let misplaced = seeded(Seed::Misplaced);
    let refute = Refute { walk, replay, misplaced };
    let mut claims = vec![controls(walk, &refute), reachability(walk, routes, &refute)];
    let unknown = [
        (Fact::NoRuntimeError, "the closed list of refusals a source declares (LLP 1172.024 step 3) and a search over the device world (V3)"),
        (Fact::Termination, "the compiler's bound on every action, derive and render, naming any input that could exceed it"),
        (Fact::Urls, "every reached state's URL opened cold and giving the same state back (P10)"),
        (Fact::Requests, "a world that fails each request the app releases, and the state its failure path shows (V3)"),
        (Fact::SingleResults, "a world that delivers answers late, twice and out of order (V3; LLP 1172.000 E19)"),
    ];
    for (fact, obligation) in unknown {
        let mut detail = "not checked by the hostless walk".to_string();
        if let (Fact::NoRuntimeError, Some((path, message))) = (fact, walk.panicked.first()) {
            let path = path.iter().map(Input::to_string).collect::<Vec<_>>().join("; ");
            let n = walk.panicked.len();
            detail = format!("seen: the engine panicked on {n} input sequences, first on `{path}`: {message}; false needs a session that survives the panic to replay it");
        }
        claims.push(Claim::unknown(fact, obligation.into(), detail));
    }
    if seeded(Seed::OmitsFact) {
        claims.pop();
    }
    claims
}

/// The evidence of the walk, and a false claim when its counterexample replays; when it
/// does not, the claim is unknown, naming why.
impl Refute<'_> {
    fn claim(&self, fact: Fact, at: At, detail: String, assumes: Vec<String>) -> Claim {
        let (walk, replay) = (self.walk, self.replay);
        let (path, key) = at;
        let path = &path[..path.len() - self.misplaced as usize];
        let counterexample = Counterexample { inputs: path.iter().map(Input::to_string).collect() };
        let replayed =
            replay(path).and_then(|r| counterexample.replayed(key, r.key, r.checkpoint, r.inputs));
        match replayed {
            Ok(c) => Claim::refuted(fact, Evidence::of(walk.walked.clone()), c, detail, assumes),
            Err(why) => {
                Claim::unknown(fact, format!("a counterexample that replays ({why})"), detail)
            }
        }
    }
}

fn controls(walk: &Walk, refute: &Refute) -> Claim {
    let assumes = vec![
        "the scene's names and roles are what each host's accessibility tree exposes (V8; not device-qualified)".into(),
        RUNNER.into(),
    ];
    let unnamed = walk.states.iter().find_map(|s| {
        let bad = s.observed.controls.iter();
        let bad = bad
            .filter(|c| c.name.trim().is_empty() || matches!(c.role.as_str(), "none" | "absent"));
        bad.map(|c| (s, c)).next()
    });
    let unread = walk.states.iter().find_map(|s| Some((s, s.observed.unread.as_ref()?)));
    if let (None, Some((state, why))) = (unnamed, unread) {
        let n = walk.states.iter().filter(|s| s.observed.unread.is_some()).count();
        let obligation =
            format!("a scene for every reached state ({why}, at {})", state.observed.url);
        let detail = format!("{n} of {} states have no scene the walk can read", walk.states.len());
        return Claim::unknown(Fact::Controls, obligation, detail);
    }
    let Some((state, control)) = unnamed else {
        let n: usize = walk.states.iter().map(|s| s.observed.controls.len()).sum();
        let detail = format!("{n} controls across {} states each have a role and a non-empty name; the compiler only warns of a button with no name and says nothing of a field with none, and only a state shows a name that is empty at run time", walk.states.len());
        return Claim::held(Fact::Controls, Evidence::of(walk.walked.clone()), detail, assumes);
    };
    let detail = format!(
        "node {} ({}) at {} has the name {:?}",
        control.node, control.role, state.observed.url, control.name
    );
    let at = (&state.path[..], state.observed.key);
    refute.claim(Fact::Controls, at, detail, assumes)
}

fn reachability(walk: &Walk, routes: &[Route], refute: &Refute) -> Claim {
    let assumes = vec![
        format!("each route parameter takes the value `{PARAMETER}`"),
        "the router's value names the route on top of the selected stack".into(),
        RUNNER.into(),
    ];
    let reached =
        |r: &Route| walk.states.iter().find(|s| s.observed.route.as_deref() == Some(&r.name));
    let unreached: Vec<&Route> = routes.iter().filter(|r| reached(r).is_none()).collect();
    let Some(first) = unreached.first() else {
        let how = routes.iter().filter_map(|r| {
            let s = reached(r)?;
            let path = s.path.iter().map(Input::to_string).collect::<Vec<_>>();
            Some(format!("{} by `{}`", r.name, path.join("; ")))
        });
        let detail =
            format!("every declared route is reached: {}", how.collect::<Vec<_>>().join(", "));
        return Claim::held(Fact::Reachability, Evidence::of(walk.walked.clone()), detail, assumes);
    };
    let names = unreached.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", ");
    let detail = format!("not reached from its URL or from launch within the bound: {names}");
    let landed = walk.states.iter().find(|s| s.path == [Input::Open(first.url.clone())]);
    let Some(state) = landed else {
        let refused = walk.refused.iter().find(|(u, _)| *u == first.url);
        let why = refused.map_or("it reached no state".into(), |(_, why)| why.clone());
        let obligation =
            format!("a counterexample that replays (opening `{}` is refused: {why})", first.url);
        return Claim::unknown(Fact::Reachability, obligation, detail);
    };
    let detail = format!(
        "{detail}; `{}` opens {} instead",
        first.url,
        state.observed.route.as_deref().unwrap_or("no route")
    );
    let at = (&state.path[..], state.observed.key);
    refute.claim(Fact::Reachability, at, detail, assumes)
}
