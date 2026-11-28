use crate::gltf_animation::{read, Budget};
use crate::gltf_json;
use exact_game_asset::animation::RigNode;
use exact_game_asset::model::NONE;
use exact_game_core::math::Pose;

fn source(count: usize) -> (gltf_json::Json, Vec<u8>) {
    let animations = (0..count).map(|i| format!(r#"{{"name":"clip{i}","samplers":[{{"input":0,"output":1}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"rotation"}}}}]}}"#)).collect::<Vec<_>>().join(",");
    let json = format!(
        r#"{{"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":4}},{{"buffer":0,"byteOffset":4,"byteLength":16}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":1,"type":"SCALAR"}},{{"bufferView":1,"componentType":5126,"count":1,"type":"VEC4"}}],"animations":[{animations}]}}"#
    );
    let bin = [0.0f32, 0.0, 0.0, 0.0, 1.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect();
    (gltf_json::parse(json.as_bytes()).unwrap(), bin)
}

#[test]
fn descriptors_are_refused_before_the_record_limit_is_exceeded() {
    let (json, bin) = source(10_000);
    let nodes: Vec<_> = (0..60_000)
        .map(|source| RigNode {
            parent: NONE,
            source,
            name: "",
            rest: Pose::IDENTITY,
        })
        .collect();
    let mut budget = Budget::new(0);
    let result = read(&json, &bin, &nodes, 1, 0, &mut budget);
    assert_eq!(result.err().unwrap().id, "A-model-animation-limit");
    assert_eq!(budget.allocated, 0);
}

#[test]
fn allocation_admission_counts_work_at_two_sizes_and_refuses_an_unbounded_seed() {
    let (json, bin) = source(50);
    for count in [8, 64] {
        let nodes: Vec<_> = (0..count)
            .map(|source| RigNode {
                parent: NONE,
                source,
                name: "",
                rest: Pose::IDENTITY,
            })
            .collect();
        let limit = count as usize * 24 * 4;
        let judge = |allocated| allocated <= 3 * limit;
        let mut budget = Budget::new(0);
        budget.limit = limit;
        assert_eq!(
            read(&json, &bin, &nodes, 1, 0, &mut budget)
                .err()
                .unwrap()
                .id,
            "A-model-animation-limit"
        );
        assert_eq!(budget.allocated, 0);
        assert!(judge(budget.allocated));
        let mut unbounded = Budget::new(0);
        read(&json, &bin, &nodes, 1, 0, &mut unbounded).unwrap();
        assert!(!judge(unbounded.allocated));
        println!(
            "nodes={count} limit={limit} allocated={} seed={}",
            budget.allocated, unbounded.allocated
        );
    }
}
