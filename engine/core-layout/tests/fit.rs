//! The adapter's job sizes a root the surrounding layout does not size to its content.
use exact_core::{
    layout_seam::{Constraints, Container, ContainerItem, ContainerReceipt},
    style_ir::{Align, StyleValue},
    CoreFault, SlotId,
};

fn item(slot: u32) -> ContainerItem {
    ContainerItem {
        leaf: None,
        child: None,
        node: SlotId {
            slot,
            generation: 0,
        },
        size: [StyleValue::Length(40 * 64), StyleValue::Length(10 * 64)],
        limits: [[StyleValue::Auto; 2]; 2],
        padding: [StyleValue::Length(0); 4],
        border: [0; 4],
        border_box: false,
        align_self: 0,
        overflow: [0, 0],
        shrink: 1.,
    }
}

/// Two 40 px blocks in a 200 px space: a definite root is 200 px wide, a fitted one 40.
fn check(
    job: fn(&Container, &[ContainerItem]) -> Result<ContainerReceipt, CoreFault>,
) -> Result<(), String> {
    for (definite, width) in [(true, None), (false, Some(40 * 64))] {
        let container = Container {
            overflow: [0, 0],
            space: Constraints::new(200 * 64, 0),
            width_is_definite: definite,
            height_is_definite: false,
            flex: false,
            wrap: 0,
            row: false,
            rtl: false,
            align: Align::Stretch,
            gap: [0, 0],
            justify: 0,
            align_content: 0,
        };
        let receipt = job(&container, &[item(1), item(2)]).map_err(|e| format!("{e:?}"))?;
        let ys: Vec<_> = receipt.frames.iter().map(|f| f.rect.y).collect();
        if receipt.width != width || ys != [0, 10 * 64] {
            return Err(format!(
                "definite {definite}: width {:?}, item tops {ys:?}",
                receipt.width
            ));
        }
    }
    Ok(())
}

#[test]
fn a_root_without_a_definite_width_takes_its_contents_fit() {
    check(exact_core_layout::job).unwrap();
}

/// Seed: the adapter's own job, with the root's fitted width dropped.
#[test]
fn a_job_that_lays_a_fitted_root_out_at_the_available_width_is_refused() {
    fn seeded(c: &Container, items: &[ContainerItem]) -> Result<ContainerReceipt, CoreFault> {
        let definite = Container {
            width_is_definite: true,
            ..*c
        };
        exact_core_layout::job(&definite, items)
    }
    assert!(check(seeded).unwrap_err().contains("definite false"));
}
