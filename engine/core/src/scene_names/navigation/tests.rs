extern crate std;
use super::*;
use std::time::Instant;
fn mounted(count: usize) -> Navigation {
    let mut tree = Navigation::default();
    for rank in 0..count {
        let node = rank as u32 + 1;
        tree.nodes.insert(
            node,
            Node {
                facts: 0,
                children: Vec::new(),
                name: Some("same".into()),
                start: rank,
                end: rank + 1,
            },
        );
        tree.order.push(node);
        tree.names
            .entry("same".into())
            .or_default()
            .push((rank, node, true));
    }
    tree.routes.push((
        ChromeRoute {
            node: count as u32,
            key: None,
            back: None,
            mode: 0,
            scroll: 0,
        },
        Some("same".into()),
    ));
    tree
}
#[test]
fn locating_a_scroll_target_skips_same_named_nodes_in_other_routes() {
    for count in [8usize, 64] {
        let bound = count.ilog2() as usize + 1;
        for (seeded, label) in [(false, "indexed"), (true, "linear seed")] {
            let mut probes = 0;
            let mut index_rows = 0;
            let tree = mounted(count);
            let start = Instant::now();
            let resolved = tree
                .resolve_by(
                    || index_rows += 1,
                    |ids, rank| {
                        if seeded {
                            ids.iter()
                                .position(|&(i, _, _)| {
                                    probes += 1;
                                    i >= rank
                                })
                                .unwrap_or(ids.len())
                        } else {
                            lower_bound(ids, rank, || probes += 1)
                        }
                    },
                )
                .unwrap();
            assert_eq!(resolved.routes().next().unwrap().scroll, count as u32);
            std::println!("{count} same-named sites: {label} {probes} selector comparisons in {:?}, bound {bound}",start.elapsed());
            assert_eq!(index_rows, count);
            assert_eq!(probes <= bound, !seeded);
        }
    }
}
