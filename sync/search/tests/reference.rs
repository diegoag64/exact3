//! Searches of the reference core through the public owner.

mod support;

use exact_sync_client::ReferenceClient;

support::fixed_menus! {
    ReferenceClient;
    reference_small: "small", 7;
    reference_lean: "lean", 6;
    reference_altered: "altered", 6;
    reference_unknown_reason: "unknown_reason", 8;
    reference_unregistered: "unregistered", 6;
    reference_copied: "copied", 6;
    reference_tight: "tight", 6;
    reference_third: "third", 6;
    reference_third_wide: "third_wide", 6;
    #[ignore = "exhaustive release check at depth 9"]
    hourly_reference_small_9: "small", 9;
    #[ignore = "exhaustive release check at depth 9"]
    hourly_reference_lean_9: "lean", 9;
    #[ignore = "exhaustive release check at depth 9"]
    hourly_reference_altered_9: "altered", 9;
    #[ignore = "exhaustive release check at depth 9"]
    hourly_reference_unregistered_9: "unregistered", 9;
    #[ignore = "exhaustive release check at depth 9"]
    hourly_reference_copied_9: "copied", 9;
    #[ignore = "exhaustive release check at depth 9"]
    hourly_reference_tight_9: "tight", 9;
    #[ignore = "exhaustive release check at depth 9"]
    hourly_reference_third_9: "third", 9;
    #[ignore = "exhaustive release check at depth 9"]
    hourly_reference_third_wide_9: "third_wide", 9;
    #[ignore = "exhaustive release check at depth 11"]
    hourly_reference_small_11: "small", 11;
}
