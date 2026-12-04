//! What a development host does with the compiler on the origin engine (LLP 1172.026.006
//! §9, patch 3): open a [`Collecting`] from an app compiled with its source map, and trace
//! a node's style from the app compiled again. A device host opens the engine from the
//! envelope its build baked ([`Collecting::new`]) and links nothing here.
#![forbid(unsafe_code)]

use exact_engine_api::Node;
use exact_engine_interim::{Calling, Compiled, DEFAULT_VIEWPORT};
use exact_engine_origin::{Collecting, CollectionLinks, Origin, SelectedCollection};
use exact_plan::collection::{Admission, CollectionPlan};
use exact_style::StyleRead;
use exact_style_api::StyleTrace;

/// The entries on [`Collecting`] that need the compiler.
pub trait Development: Sized {
    /// Open an app compiled with its development source map, through `Calling::compiled`
    /// as an ordinary development app opens: the default viewport, every link, the kernel's
    /// monospace measure, and the map and declarations of the plan the engine runs, named
    /// against the app's directory, so its records and lookups name the app's sources.
    fn compiled(
        app: &contract::CompiledCollection,
        session: u64,
        origin: Origin,
    ) -> Result<Self, String>;

    /// Open with the admitted plan and selection that supplied the durable writer.
    fn compiled_selected(
        app: &contract::CompiledCollection,
        session: u64,
        origin: Origin,
        selection: SelectedCollection,
    ) -> Result<Self, String>;

    /// The style trace of `property` on `node`, its origins read from the app compiled again
    /// through the collection entry, then what it left owed. A source changed since launch
    /// is refused: its origins would name other rows.
    fn style_trace(&mut self, node: Node, property: &str) -> Result<StyleTrace, String>;
}

impl Development for Collecting {
    fn compiled(
        app: &contract::CompiledCollection,
        session: u64,
        origin: Origin,
    ) -> Result<Self, String> {
        let plan = CollectionPlan::decode_extended(&app.envelope, Admission::Open)
            .map_err(|error| error.to_string())?;
        let selection = CollectionLinks::for_plan(plan.declaration()).select(plan)?;
        Self::compiled_selected(app, session, origin, selection)
    }

    fn compiled_selected(
        app: &contract::CompiledCollection,
        session: u64,
        origin: Origin,
        selection: SelectedCollection,
    ) -> Result<Self, String> {
        let directory = app.directory.clone();
        // Every link is selected, so no link check reads the collection plan.
        let inner = |plan, _: &CollectionPlan| {
            let compiled = Compiled::mapped(plan, &app.map, directory)?;
            Calling::compiled(&compiled, session)
        };
        Collecting::opened_selected(selection, session, DEFAULT_VIEWPORT, origin, inner)
    }

    fn style_trace(&mut self, node: Node, property: &str) -> Result<StyleTrace, String> {
        let table = self.interim().read_development(|_, plan, app| {
            let path = app.join("app.contract");
            let again =
                contract::compile_path_collection_mapped(&path).map_err(|e| e.to_string())?;
            if Collecting::running_plan(&again.envelope)?.encode() != plan.encode() {
                return Err("the app's source changed since launch; restart the session".into());
            }
            again.map.selection_table(&plan.encode(), app)
        })?;
        let trace = (node, property, table.as_slice());
        self.style_traced(
            |engine, node, property, table| engine.style_trace_from(node, property, table),
            trace,
        )
    }
}
