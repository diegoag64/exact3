//! A display-timing query at the Android WSI boundary.
use ash::vk;
use std::collections::{BTreeMap, VecDeque};

#[derive(Default)]
pub(crate) struct TimingScript {
    pub now: u64,
    pub muted: bool,
    pub omit_times: bool,
    pub extra_query: bool,
    pub report_on_fifth_present: bool,
    /// Report each time as zero, which the extension gives for a time it could not read.
    pub unread_times: bool,
    pub calls: usize,
    pub calls_by_chain: BTreeMap<vk::SwapchainKHR, usize>,
    pub returned: usize,
    pub presents: usize,
    chains: BTreeMap<vk::SwapchainKHR, Chain>,
}

#[derive(Default)]
struct Chain {
    last: u32,
    ordinal: u64,
    tags: VecDeque<(u32, u64)>,
}

impl TimingScript {
    pub fn actual(id: u64) -> u64 {
        10_000_037 + id * 1_000_003
    }

    pub fn tag(&mut self, chain: vk::SwapchainKHR, present: vk::PresentTimeGOOGLE) {
        let c = self.chains.entry(chain).or_default();
        assert_eq!(present.desired_present_time, 0);
        assert!(
            present.present_id > c.last,
            "present ids must increase on a chain"
        );
        c.last = present.present_id;
        c.ordinal += 1;
        self.presents += 1;
        c.tags.push_back((present.present_id, c.ordinal));
    }

    pub fn release(&mut self, chain: vk::SwapchainKHR) {
        self.chains.remove(&chain);
        self.calls_by_chain.remove(&chain);
    }

    pub fn read(
        &mut self,
        chain: vk::SwapchainKHR,
        capacity: &mut u32,
        output: &mut [vk::PastPresentationTimingGOOGLE],
    ) -> usize {
        self.calls += 1;
        *self.calls_by_chain.entry(chain).or_default() += 1;
        assert_eq!((*capacity, output.len()), (10, 10), "timing call capacity");
        let Some(c) = self.chains.get_mut(&chain) else {
            return 0;
        };
        // The default schedule delivers reverse-order pairs after at least five later pictures.
        let lag = if self.report_on_fifth_present { 4 } else { 5 };
        if self.muted || (!self.report_on_fifth_present && !c.ordinal.is_multiple_of(2)) {
            return 0;
        }
        let mut next = 0;
        while next < output.len() - 2
            && c.tags
                .front()
                .is_some_and(|&(_, ordinal)| ordinal + lag <= c.ordinal)
        {
            let (id, ordinal) = c.tags.pop_front().unwrap();
            if !ordinal.is_multiple_of(17) {
                output[next] = vk::PastPresentationTimingGOOGLE::default()
                    .present_id(id)
                    .actual_present_time(if self.unread_times {
                        0
                    } else {
                        Self::actual(ordinal)
                    });
                next += 1;
            }
        }
        output[..next].reverse();
        if next > 0 {
            output[next] = output[0];
            output[next + 1] = vk::PastPresentationTimingGOOGLE::default().present_id(u32::MAX);
            next += 2;
        }
        self.returned += next;
        next
    }
}

#[test]
fn a_reused_swapchain_handle_accepts_tag_one_again() {
    use super::{Boundary, Event, Release};
    use ash::vk::Handle;

    let [chain, other] = [1, 2].map(vk::SwapchainKHR::from_raw);
    let [a, b, c] = [1, 2, 3].map(vk::SurfaceKHR::from_raw);
    let mut boundary = Boundary {
        timing: Some(TimingScript::default()),
        ..Default::default()
    };
    boundary.events.push(Event::NewChain(chain, a, None));
    boundary.events.push(Event::NewChain(other, c, None));
    let tag = vk::PresentTimeGOOGLE::default().present_id(1);
    let timing = boundary.timing.as_mut().unwrap();
    timing.tag(chain, tag);
    timing.tag(other, tag);
    let mut reports = [vk::PastPresentationTimingGOOGLE::default(); 10];
    assert_eq!(timing.read(chain, &mut 10, &mut reports), 0);
    boundary.release_chain(chain, Some(Release::Closure));
    boundary.events.push(Event::NewChain(chain, b, None));
    let timing = boundary.timing.as_mut().unwrap();
    timing.tag(chain, tag);
    assert_eq!(timing.presents, 3);
    assert_eq!(timing.calls, 1);
    assert!(!timing.calls_by_chain.contains_key(&chain));
    assert_eq!(timing.chains[&chain].ordinal, 1);
    assert_eq!(timing.chains[&chain].tags, [(1, 1)]);
    assert_eq!(timing.chains[&other].tags, [(1, 1)]);
}

#[test]
fn timing_eligibility_counts_later_presents_on_the_same_chain() {
    use ash::vk::Handle;

    let mut timing = TimingScript::default();
    let [a, b] = [1, 2].map(vk::SwapchainKHR::from_raw);
    let tag = |timing: &mut TimingScript, chain, id| {
        timing.tag(chain, vk::PresentTimeGOOGLE::default().present_id(id));
    };
    let mut reports = [vk::PastPresentationTimingGOOGLE::default(); 10];
    tag(&mut timing, a, 1);
    for id in 1..=5 {
        tag(&mut timing, b, id);
    }
    assert_eq!(
        timing.read(a, &mut 10, &mut reports),
        0,
        "another chain's presents must not make A eligible"
    );
    tag(&mut timing, a, 100);
    assert_eq!(timing.read(a, &mut 10, &mut reports), 0);
    for id in 101..=104 {
        tag(&mut timing, a, id);
    }
    assert_eq!(timing.read(a, &mut 10, &mut reports), 3);
    assert_eq!(
        (reports[0].present_id, reports[0].actual_present_time),
        (1, TimingScript::actual(1))
    );
}
