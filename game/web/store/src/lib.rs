//! A store page's optional resume entry. A game invokes [`export!`] beside its
//! web exports only when its page declares a store. Both hosts install the
//! session's reconciliation through `Session::resume_live`.
#![forbid(unsafe_code)]

/// Captures a loaded world's held controls for release before later input.
/// Refuses a missing world or a poisoned session.
pub fn resume_live(session: &mut exact_game_web::Session) -> u32 {
    let done = session.shared().resume_live();
    session.done(done)
}

/// Exports a store game's resume entry beside `exact_game_web::export!`.
#[macro_export]
macro_rules! export {
    () => {
        $crate::web::calls! {
            resume_live(s) -> u32 = $crate::resume_live(s);
        }
    };
}

#[doc(hidden)]
pub use exact_game_web as web;
