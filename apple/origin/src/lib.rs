//! Store startup for the selected Apple product (LLP 1172.026.006 §6, §8).

extern crate exact_apple_shown;

use exact_apple_session::links::Registry;
use exact_collection_door::{CollectionReply, CollectionWork, Collections};
use exact_engine_api::{StyledPlatform, Verdict, Viewport};
use exact_engine_interim::SelectedLinks;
use exact_engine_origin::{descriptor, Collecting, CollectionCapability, Origin, OriginSource};
use exact_origin_start::{Collection, Launched, StartRefused, Starting, Why};
use exact_plan::collection::{Admission, CollectionPlan};
use exact_runner::runner::Draws;
use exact_store_file_host::{collection_partition, NativeDirectory};
use std::{ffi::c_void, path::PathBuf, time::Duration};

type OriginRegistry = Registry<OriginSource>;

extern "C" {
    fn exact_apple_origin_product_links() -> *mut c_void;
}

/// # Safety
/// The result transfers once to the owner of this product's startup.
#[no_mangle]
pub unsafe extern "C" fn exact_origin_links_create() -> *mut c_void {
    OriginRegistry::core().into_raw()
}

/// # Safety
/// The registry must be live and exclusively borrowed.
#[no_mangle]
pub unsafe extern "C" fn exact_origin_links_lists(links: *mut c_void) {
    (*links.cast::<OriginRegistry>()).select_lists();
}

/// # Safety
/// The registry must be live and exclusively borrowed.
#[no_mangle]
pub unsafe extern "C" fn exact_origin_links_list_seek(links: *mut c_void) {
    (*links.cast::<OriginRegistry>()).select_seek();
}

/// # Safety
/// The registry must be live and exclusively borrowed.
#[no_mangle]
pub unsafe extern "C" fn exact_origin_links_requests(links: *mut c_void) {
    (*links.cast::<OriginRegistry>()).select_requests();
}

/// The link qualification carries the host while its window startup is still unavailable.
#[no_mangle]
pub extern "C" fn exact_origin_unmounted_session() -> *mut c_void {
    eprintln!("The origin product has no window startup.");
    std::ptr::null_mut()
}

pub struct OriginEngine(pub Collecting);

impl Collection for OriginEngine {
    type Capability = CollectionCapability;

    fn opening(&mut self) -> Option<CollectionWork<Self::Capability>> {
        self.0.opening()
    }

    fn take_collection_work(&mut self) -> Vec<CollectionWork<Self::Capability>> {
        self.0.take_collection_work()
    }

    fn deliver_collection(
        &mut self,
        capability: &Self::Capability,
        reply: CollectionReply,
    ) -> Verdict {
        self.0.deliver_collection(capability, reply)
    }

    fn close_served(&mut self) {
        self.0.close_served();
    }

    fn unsaved(&self) -> usize {
        self.0.unsaved()
    }

    fn unconfirmed(&self) -> usize {
        self.0.unconfirmed()
    }

    fn rollbacks_owed(&self) -> usize {
        self.0.rollbacks_owed()
    }

    fn unstored_replies(&self) -> usize {
        self.0.unstored_replies()
    }

    fn unshown_refusals(&self) -> usize {
        self.0.unshown_refusals()
    }
}

/// Start on the writer's directory, then construct the engine on the owner that pumps it.
#[no_mangle]
pub fn exact_apple_origin_start(
    envelope: Vec<u8>,
    path: PathBuf,
    session: u64,
    platform: Box<dyn StyledPlatform>,
    viewport: Viewport,
    silent: Duration,
    wake: Box<dyn Fn() + Send + Sync>,
) -> Result<Starting<OriginEngine>, StartRefused> {
    let plan =
        CollectionPlan::decode(&envelope, Admission::Open).map_err(|error| StartRefused {
            name: String::new(),
            path: path.clone(),
            why: Why::Envelope(error.to_string()),
        })?;
    let partition = collection_partition(&plan.plan().app_id, &plan.declaration().name);
    let envelope = std::rc::Rc::new(envelope);
    let delivered = envelope.clone();
    exact_origin_start::start(
        &envelope,
        path,
        move || NativeDirectory::new(partition, Default::default()),
        descriptor,
        silent,
        wake,
        move |launched| {
            // The generated registry transfers its product's typed links to this owner.
            let links =
                unsafe { OriginRegistry::take(exact_apple_origin_product_links()) }.selected();
            open_styled(&delivered, session, platform, viewport, links, launched)
        },
    )
}

#[inline(never)]
fn open_styled(
    envelope: &[u8],
    session: u64,
    platform: Box<dyn StyledPlatform>,
    viewport: Viewport,
    links: SelectedLinks<OriginSource>,
    launched: Launched,
) -> Result<OriginEngine, String> {
    let origin = Origin {
        app_id: launched.app_id,
        epoch: launched.epoch,
        draws: Draws::Live(Box::new(|| {
            let mut key = [0; 16];
            getrandom::fill(&mut key).expect("draw an origin key from system entropy");
            key
        })),
    };
    Collecting::from_styled_selected::<true>(envelope, session, platform, viewport, links, origin)
        .map(OriginEngine)
}
