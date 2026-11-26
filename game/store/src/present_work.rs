//! Presentation work counts and development-only mutations.

/// A behaviour of `present` broken on purpose, for its check to refuse
/// (LLP 1177.010 W1). It can be injected in a development build only.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentFault {
    /// Every marked row is gathered before any scope asks.
    GatherUnscoped,
    /// The columns' marked rows are gathered by one sort, not merged.
    GatherBySort,
    /// Marks outside current and previous scope membership are admitted.
    GatherUnrelated,
    /// Temporary storage is discarded before each group gathers.
    AllocateScratch,
    /// Equal entity looks are boxed again before commit.
    AllocateDeclarations,
    /// Walking a changed resource's users allocates a traversal stack.
    AllocateResourceWalk,
    /// Scopes are stored densely up to the highest entity index.
    DenseScopes,
    /// Finding a changed resource's users scans every registered user.
    ScanResourceUsers,
    /// Present's sorts allocate fresh scratch on every call.
    AllocateSort,
    /// A retained scope is removed and reinserted on every rerun.
    ReinsertScope,
    MissRow,
    MissColumn,
    MissResource,
    MissLife,
    MissTick,
    MissRevision,
    MissEpoch,
    /// The previous rule reruns on any component mark of an owner.
    AnyOwnerMark,
    /// Marks are walked even when no scope read their column.
    WalkUnread,
    /// Every member is listed on a resting present.
    RebuildMembers,
    MissMembership,
    MissSettings,
    MissReset,
    CatchClearsAbort,
    AllowDuplicate,
    RetainStorage,
    PublishEarly,
    JudgeEarly,
    SecondLookup,
    FreshRun,
    CloneDuringPublish,
    ClearOutsideReads,
    RepackProof,
    RetainDeclarations,
    ScanHandoff,
    CheckedCounters,
    StaleLookSlot,
    SearchRetainedSlot,
    /// An insertion uses the publication serial as its lifetime, including after an abort.
    PublicationSerialBirth,
    CheckedLookups,
    CheckedPageProbes,
    CheckedRowProbes,
    /// A spare index replays the batch it missed at its next edit, in whichever
    /// present makes one.
    SpareAtNextEdit,
}

/// Work `present` counts in a development build; zero in a release.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresentWork {
    /// Entities gathered from the marks of the saved and derived columns.
    pub gathered: u64,
    /// Comparisons that put them in order.
    pub comparisons: u64,
    /// Input marks, membership entries and merge entries visited.
    pub visited: u64,
    /// Entries written to temporary lists, masks and the emitted union.
    pub copied: u64,
    /// Slots allocated for temporary candidate storage.
    pub allocated: u64,
    /// Membership entries and comparisons used to join current and prior members.
    pub membership: u64,
    /// Scope map comparisons or dense scope slots touched on commit.
    pub scope_slots: u64,
    /// Index comparisons and visited user entries resolving changed resources.
    pub user_steps: u64,
    pub page_probes: u64,
    pub row_probes: u64,
    pub full_slots: u64,
    pub watermarks: u64,
    /// Index comparisons and cached row probes.
    pub lookups: u64,
    /// Staged ownership comparisons, excluding look equality, sorting and index probes.
    pub judgments: u64,
    /// Entries written into a spare index to bring it level with the published one.
    pub replayed: u64,
}
