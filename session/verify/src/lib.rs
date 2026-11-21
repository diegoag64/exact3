//! The hostless `exact verify` (LLP 1172.025 A8, step 8): a bounded walk over the inputs a
//! session already takes, and a receipt whose every claim states its evidence (LLP 1172.024
//! V4, V13). The walk opens the app's declared routes from launch and, in each state it
//! reaches, presses each control that takes a press, scrolls each list and scroll view to its
//! end and goes Back, each a fresh engine replayed from launch. It checks runtime errors,
//! controls, reachability and cold URL round trips. A fresh session replays a false claim's
//! counterexample before the claim is reported.
#![forbid(unsafe_code)]
mod authored;
mod call_failures;
mod call_ordering;
mod child;
mod facts;
mod failure_replay;
mod failure_view;
mod key;
mod replay;
mod requests;
mod results;
mod seed;
mod served;
#[cfg(test)]
mod termination_tests;
mod urls;
mod walk;
mod world;

pub use exact_session_verify_api as api;
pub use served::{receipt, served, SEED};
pub use world::{Answers, Process};

use api::{Merge, Receipt};
use exact_engine_calls::AppSources;
use exact_engine_interim::{Calling, Compiled, Interim};
use exact_session::Carrying;
use facts::{Route, PARAMETER, UNMATCHED};
use std::path::Path;
use world::World;

/// The walk's bound and how it counts states.
#[derive(Clone, Debug)]
pub struct Options {
    /// Inputs after an open, at most.
    pub depth: u32,
    /// States visited, at most.
    pub budget: u64,
    pub merge: Merge,
    /// The engine each fork builds.
    pub built: Built,
    /// A seeded failure, for the checks that must refuse it; none outside them.
    #[doc(hidden)]
    pub seed: Option<Seed>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            depth: DEPTH,
            budget: BUDGET,
            merge: Merge::Key,
            built: Built::Development,
            seed: None,
        }
    }
}

/// The engine the walk forks.
#[derive(Clone, Copy, Debug)]
pub enum Built {
    /// The session's: compiled once, with its source map and the development router.
    Development,
    /// From the delivered plan by `build`, the constructor a host uses with the links its
    /// registry selects, so that a walk sees what that host does.
    Host(fn(&[u8], u64) -> Result<Interim, String>),
}

/// The blocking verify's bound: what fits in seconds on the four apps.
pub const DEPTH: u32 = 6;
pub const BUDGET: u64 = 400;

/// Each seeded failure the checks refuse (LLP 1177.010 W1).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    /// A walk cut by its budget reports no cut.
    CutClaimsWhole,
    /// A counterexample drops its last input, so it does not replay.
    Misplaced,
    /// The receipt is built without one fact's claim.
    OmitsFact,
    /// The not-found route is opened at a URL of one segment, which a pattern can match.
    ShortUnmatched,
    /// The engine panics where the location table refuses a pushed URL, in the walk and in
    /// the session that replays it.
    RestoresPanic,
    /// Uses the live URL projection as its own cold control.
    UrlUsesLive,
    /// Reports a hidden failure as presented.
    RequestSkipsPresentation,
    /// Skips calls cancelled by a reply after their release.
    CallSkipsLaterCancelled,
    /// Lets the first missing failure hide a replayable one.
    RequestStopsAtFirstFailure,
    /// Writes a different failure word into the test.
    RequestWrongFailureWord,
    /// A duplicate uses another release's live capability.
    ResultRedirectsDuplicate,
    /// Skips render binding bodies in the termination analysis.
    TerminationOmitsRender,
    /// Compiles the auxiliary entry without its warning locations.
    TerminationUnmappedEntry,
    /// Drops one compiler warning from the termination obligation.
    TerminationDropsWarning,
    /// Drops the refusal of an unread scene before reporting claims.
    SceneSkipsUnread,
    /// Skips the engine's next due timer.
    TimerSkipsDeadline,
    #[cfg(test)]
    TimerExtraInput,
    #[cfg(test)]
    ResultExtraArrival,
    #[cfg(test)]
    ResultRedirectsRetiredCall,
    #[cfg(test)]
    RequestExtraFailure,
    #[cfg(test)]
    RequestExtraWitness,
    #[cfg(test)]
    CallExtraFailure,
    #[cfg(test)]
    UrlExtraOpen,
}

/// Why no receipt was made.
#[derive(Debug)]
pub enum Refusal {
    /// The app's source does not compile.
    NoApp(String),
    /// The walk or the receipt failed.
    Failed(String),
}

/// Verify the app in directory `app`. Its calls, if its plan has an app source, are answered
/// by `answers`, or else by the carrier `carrying` starts; a counterexample is replayed by a
/// fresh session with the same carrier.
pub fn verify(
    app: &Path,
    options: &Options,
    carrying: Carrying,
    answers: Option<Box<dyn Answers>>,
) -> Result<Receipt, Refusal> {
    let compiled = Compiled::new(&app.join("app.contract")).map_err(Refusal::NoApp)?;
    let tests = authored::read(app).map_err(Refusal::NoApp)?;
    walked(app, &compiled, options, carrying, answers, tests).map_err(Refusal::Failed)
}

/// The capability identity of the walk's engines: none of them meets another session's work.
const SESSION: u64 = 1;

/// The walk over engines built from the app compiled once: a fork is an open and a replay.
fn walked(
    app: &Path,
    compiled: &Compiled,
    options: &Options,
    carrying: Carrying,
    answers: Option<Box<dyn Answers>>,
    tests: Vec<contract_syntax::TestDecl>,
) -> Result<Receipt, String> {
    let plan = compiled.plan();
    let termination = if options.seed == Some(Seed::TerminationOmitsRender) {
        contract::check_app_termination_omitting_bindings(plan, app)
    } else if options.seed == Some(Seed::TerminationUnmappedEntry) {
        contract::check_app_termination_without_entry_maps(plan, app)
    } else {
        contract::check_app_termination(plan, app)
    };
    let router = plan.router.map(|s| plan.str(plan.slot(s).name).to_string());
    let router = router.unwrap_or_default();
    // A URL with more segments than any pattern, so that no pattern matches it.
    let segments = |r: &exact_plan::RoutesRow| {
        plan.str(r.pattern).split('/').filter(|s| !s.is_empty()).count()
    };
    let longest = plan.routes.iter().map(segments);
    let mut unmatched = UNMATCHED.to_string() + &"/x".repeat(longest.max().unwrap_or(0));
    if options.seed == Some(Seed::ShortUnmatched) {
        unmatched = UNMATCHED.into();
    }
    let routes: Vec<Route> = (plan.routes.iter().zip(1..))
        .map(|(r, number)| {
            let pattern = plan.str(r.pattern);
            let segments = pattern.split('/').map(|s| match s.starts_with(':') {
                true => PARAMETER,
                false => s,
            });
            let url = segments.collect::<Vec<_>>().join("/");
            let url = if r.notfound { unmatched.clone() } else { url };
            let name = plan.str(r.name).to_string();
            Route { name, url, number }
        })
        .collect();
    let mut roots = vec!["/".to_string()];
    roots.extend(routes.iter().map(|r| r.url.clone()));
    let roots = roots.iter().enumerate().filter(|(i, u)| !roots[..*i].contains(u));
    let roots: Vec<String> = roots.map(|(_, u)| u.clone()).collect();
    let url_projection = urls::Projection::new(plan)?;
    let calls = !Interim::app_sources(&plan.encode())?.is_empty();
    if calls && matches!(options.built, Built::Host(_)) {
        return Err("a host's build of an engine with app calls is not walked: walk it as the session builds it".into());
    }
    let journal = child::Journal::from_env()?;
    let mut world = match (calls, answers) {
        (false, _) => World::new(None),
        (true, Some(answers)) => World::new(Some(answers)),
        (true, None) => World::new(Some(Box::new(Process::start(carrying(app)?())?))),
    };
    let context = walk::Context::new(&router, &journal, &url_projection, plan);
    let walk = match (calls, options.seed, options.built) {
        (_, _, Built::Host(build)) => {
            let bytes = plan.encode();
            let make = || build(&bytes, SESSION);
            walk::walk(&make, &mut world, &roots, &context, options)?
        }
        (false, Some(Seed::RestoresPanic), _) => {
            let make = || Interim::compiled(compiled, SESSION).map(seed::Panics);
            walk::walk(&make, &mut world, &roots, &context, options)?
        }
        (false, ..) => {
            let make = || Interim::compiled(compiled, SESSION);
            walk::walk(&make, &mut world, &roots, &context, options)?
        }
        (true, ..) => {
            let make = || Calling::<AppSources>::compiled(compiled, SESSION);
            walk::walk(&make, &mut world, &roots, &context, options)?
        }
    };
    let replay = |path: &[walk::Input], panics| {
        replay::replay(app, carrying.clone(), (path, panics), (&router, &journal), options.seed)
    };
    let urls = walk.urls.claim(&walk.walked, &replay, app, carrying.clone(), plan);
    let requests = walk.requests.claim(&walk, &replay, app, carrying.clone(), &context, calls);
    let single_results = walk.results.claim(&walk.walked, app, carrying.clone(), &context, calls);
    let mut claims =
        facts::claims(&walk, &routes, &replay, options, [urls, requests, single_results]);
    claims.push(facts::termination(termination, app, options.seed));
    let properties =
        tests.iter().map(|t| authored::check(t, app, compiled, options, calls, &journal)).collect();
    let engine = match options.built {
        Built::Development => "the session's own engine, with no host, at a 390 x 844 viewport, text measured monospace",
        Built::Host(_) => "a host's engine, built from the delivered plan with the links its registry selects, at a 390 x 844 viewport, text measured by the host's platform",
    };
    let mut world = vec![
        engine.to_string(),
        "HTTP is withheld in the main walk; separate worlds inject failures and late, duplicate and newer-first HTTP replies".into(),
        if plan.timers.is_empty() {
            "time does not move".into()
        } else {
            "the walk may take the next engine deadline when the plan declares timers".into()
        },
    ];
    if calls {
        world.push("each app call is answered by the app's carrier once per source and arguments, and that answer is kept".into());
        world.push("the app-call failure world withholds carrier replies from the selected release batch onward and delivers one protocol failure".into());
        world.push("the app-call ordering world holds selected calls for late, duplicate and newer-first delivery and tries one same-identity root pair across an engine restore".into());
    }
    let name = app.canonicalize().map_err(|e| e.to_string())?;
    let name = name.file_name().map(|n| n.to_string_lossy().to_string());
    Receipt::with_properties(name.unwrap_or_default(), world, claims, properties)
}
