use super::{Census, accepts, bound::accepted_up_to, text};
mod sprites;
use exact_game_2d::Atlas;
use exact_game_3d::{EnvironmentMap, LocalShadows, ModelAssets, ShadowQuality, Shadows, Shape, Solids};
use exact_game_asset::model_picture::CLASSES;
use exact_game_asset::{Cells, Entry, Kind, Place, Sampling, Shelf, catalogue};
use exact_game_post::{
    AmbientOcclusion, Bloom, ContactShadows, Grade, Outline, Post, ToneMap, Vignette,
};

pub fn enumerate(census: &mut Census) {
    sprites::enumerate(census);
    for alpha in [0, 255] {
        census.producer(
            &format!("tile-alpha-{alpha}"),
            exact_game_tiles::Tiles::new(Atlas::flat(1, 1, &[[0, 0, 0, alpha]])),
        );
    }
    let shadowed =
        |n: u32| accepts(move || Solids::new().shadows(Shadows::new().cascades(n).size(16)));
    let cascades = accepted_up_to(1, 64, shadowed).unwrap();
    // A cascade's side is data.
    let side = |size: u32| {
        let mut s = Solids::new();
        s.shape(Shape::plane(1., 1.));
        s.shadows(Shadows::new().cascades(1).size(size));
        text(s)
    };
    assert_eq!(
        side(16),
        side(4096),
        "a cascade's side selects text; sweep it"
    );
    // A picture outside the classes, or a border past one, is refused.
    let (smallest, largest) = (CLASSES[0], CLASSES[CLASSES.len() - 1]);
    for (side, border) in [
        (smallest / 2, 1),
        (largest * 2, 1),
        (largest * 2, 0),
        (smallest, 2),
    ] {
        let refused = !accepts(move || {
            model_assets_of(&[(side, border)]).unwrap();
        });
        assert!(
            refused,
            "a model picture of {side} with border {border} is accepted; sweep it"
        );
    }
    // `with_capabilities` enforces GPU compression admission and selects no shader text.
    let astc = exact_game_asset::model_picture::Encoding::Astc4x4;
    let compressed = catalogue::write(
        256,
        [0; 2],
        &[Entry {
            handle: 1,
            digest: 1,
            group: 0,
            bytes: (16 + astc.chain_bytes(256)) as u32,
            kind: Kind::ModelPicture,
            place: Place::Unplaced,
            sampling: Sampling::Linear,
            border: 1,
            layer: 0,
            origin: [0; 2],
            size: [256; 2],
            cells: Cells::Grid([9, 1]),
            keepers: astc as u32,
        }],
        &[],
    );
    assert!(
        ModelAssets::with_capabilities(Shelf::default(), &compressed, Default::default()).is_err(),
        "compressed pool without ASTC capability must be refused"
    );
    let mut with_astc = Solids::new();
    with_astc.models(
        ModelAssets::with_capabilities(
            Shelf::default(),
            &compressed,
            exact_gpu_device::Capabilities::TEXTURE_COMPRESSION_ASTC,
        )
        .unwrap(),
    );
    let mut with_rgba = Solids::new();
    with_rgba.models(model_assets_of(&[(256, 1)]).unwrap());
    assert_eq!(
        text(with_astc),
        text(with_rgba),
        "with_capabilities selects text; sweep it"
    );
    // Solids alone, panes, or an attached model catalogue.
    // Glows and effects each join every other choice. The effects sweep includes
    // animated palettes and sockets.
    for cascades in 0..=cascades {
        for clustered in [false, true] {
            for mode in 0..5 {
                for (glowing, effects) in
                    [(false, false), (true, false), (false, true), (true, true)]
                {
                    if mode >= 3 && !effects {
                        continue;
                    }
                    let mut solids = Solids::new();
                    solids.shape(Shape::plane(1., 1.));
                    if cascades > 0 {
                        solids.shadows(Shadows::new().cascades(cascades).size(16));
                    }
                    if clustered && mode != 4 {
                        solids.lamps();
                    }
                    if glowing {
                        solids.glows();
                    }
                    if mode == 1 {
                        solids.panes();
                    }
                    if mode == 2 {
                        solids.models(model_assets_of(&[]).unwrap());
                    }
                    if effects {
                        solids.effects();
                    }
                    let glow = if glowing { "-1" } else { "" };
                    let motion = match mode {
                        3 => "-animated",
                        4 => "-socketed",
                        _ => "",
                    };
                    let effects = if effects { "-effects" } else { "" };
                    let case = format!(
                        "solids-{cascades}-{}-{}{glow}{motion}{effects}",
                        u8::from(clustered),
                        mode.min(2)
                    );
                    match mode {
                        3 => {
                            let (animated, _) = solids
                                .animated_models(model_assets_of(&[]).unwrap(), 1, 4)
                                .unwrap();
                            census.producer(&case, animated);
                        }
                        4 => {
                            let (mut socketed, _) = solids
                                .socket_models(model_assets_of(&[]).unwrap(), 1, 4)
                                .unwrap();
                            if clustered {
                                socketed.socket_lamps();
                            }
                            census.producer(&case, socketed);
                        }
                        _ => census.producer(&case, solids),
                    }
                }
            }
        }
    }
    census.producer("mesh-linear", exact_game_drift::meshes().linear());
    // The census's effects are the engine's built-ins, in its order.
    let all = (0..4).fold(Post::new(), add_effect);
    assert_eq!(
        text(Post::builtins()),
        text(all),
        "Post::builtins() is not the census's four effects; widen the census's effects"
    );
    post(census, &mut Vec::new());
    let bloom = || {
        Post::new()
            .effect::<Vignette>()
            .effect::<Bloom>()
            .effect::<Grade>()
    };
    census.producer("post-bloom-builder", bloom());
    census.producer(
        "post-bloom-declared",
        exact_game_post::post!(Vignette, Bloom, Grade),
    );
    census.producer("post-bloom-builder-lit", bloom().lit());
    census.producer(
        "post-bloom-declared-lit",
        exact_game_post::post!(lit; Vignette, Bloom, Grade),
    );
    // Wave 0 swept coverage: ShadowQuality::High, translucency, IBL, mip_lod_bias,
    // dither_discard, AmbientOcclusion, and ContactShadows (LLP 1232.000 D1).
    let mut high_shadow = Solids::new();
    high_shadow.shape(Shape::plane(1., 1.));
    high_shadow.shadows(
        Shadows::new()
            .cascades(2)
            .size(16)
            .quality(ShadowQuality::High)
            .filter_radius(1.5),
    );
    high_shadow.effects();
    high_shadow.cloud_shadow();
    high_shadow.translucency();
    high_shadow.dither_discard(false);
    high_shadow.mip_lod_bias(-0.5);
    high_shadow.ibl(census_env_map());
    census.producer("solids-high-ibl-translucency-nodither", high_shadow);
    let mut high_models = Solids::new();
    high_models.shape(Shape::plane(1., 1.));
    high_models.shadows(
        Shadows::new()
            .cascades(3)
            .size(16)
            .quality(ShadowQuality::High),
    );
    high_models.effects();
    high_models.translucency();
    high_models.dither_discard(true);
    high_models.ibl(census_env_map());
    high_models.models(model_assets_of(&[]).unwrap());
    census.producer("solids-high-models-ibl", high_models);
    census.producer(
        "post-ao-contact-lit",
        Post::new()
            .effect::<AmbientOcclusion>()
            .effect::<ContactShadows>()
            .effect::<Bloom>()
            .effect::<ToneMap>()
            .lit(),
    );
    // LLP 1232.004 swept coverage: local shadows across 0/1/3 cascades, IBL, animated, and socketed models.
    for cascades in [0u32, 1, 3] {
        let mut s = Solids::new();
        s.shape(Shape::plane(1., 1.));
        if cascades > 0 {
            s.shadows(Shadows::new().cascades(cascades).size(16));
        }
        s.lamps();
        s.local_shadows(LocalShadows::new().atlas_size(256).tile_size(64).max_tiles(8));
        census.producer(&format!("solids-local-shadows-c{cascades}"), s);
    }
    let mut anim_local = Solids::new();
    anim_local.shape(Shape::plane(1., 1.));
    anim_local.shadows(Shadows::new().cascades(3).size(16).quality(ShadowQuality::High));
    anim_local.lamps();
    anim_local.local_shadows(LocalShadows::new().atlas_size(256).tile_size(64).max_tiles(8));
    anim_local.effects();
    anim_local.ibl(census_env_map());
    let (animated_local, _) = anim_local
        .animated_models(model_assets_of(&[]).unwrap(), 1, 4)
        .unwrap();
    census.producer("solids-local-shadows-animated-ibl", animated_local);
    let mut sock_local = Solids::new();
    sock_local.shape(Shape::plane(1., 1.));
    sock_local.shadows(Shadows::new().cascades(1).size(16));
    let (mut socketed_local, _) = sock_local
        .socket_models(model_assets_of(&[]).unwrap(), 1, 4)
        .unwrap();
    socketed_local.socket_lamps();
    socketed_local.local_shadows(LocalShadows::new().atlas_size(256).tile_size(64).max_tiles(8));
    census.producer("solids-local-shadows-socketed", socketed_local);
}

fn census_env_map() -> EnvironmentMap {
    let mut bytes = Vec::with_capacity(4 + 4 + 4 + 4 + 4 + 27 * 4 + 32 * 24 * 4);
    bytes.extend_from_slice(b"EIBL");
    bytes.extend_from_slice(&32u32.to_le_bytes());
    bytes.extend_from_slice(&24u32.to_le_bytes());
    bytes.extend_from_slice(&100.0f32.to_le_bytes());
    bytes.extend_from_slice(&0.0f32.to_le_bytes());
    for _ in 0..27 {
        bytes.extend_from_slice(&0.0f32.to_le_bytes());
    }
    bytes.resize(bytes.len() + 32 * 24 * 4, 128);
    EnvironmentMap::from_bytes(&bytes).expect("valid census EIBL map")
}

fn add_effect(p: Post, effect: u8) -> Post {
    match effect {
        0 => p.effect::<Vignette>(),
        1 => p.effect::<Grade>(),
        2 => p.effect::<ToneMap>(),
        _ => p.effect::<Outline>(),
    }
}

fn model_assets_of(pools: &[(u32, u32)]) -> Result<ModelAssets, String> {
    let entries = pools
        .iter()
        .enumerate()
        .map(|(i, &(side, border))| Entry {
            handle: i as u64 + 1,
            digest: i as u64,
            group: 0,
            bytes: 16 + (side * side * 4 - 1) / 3 * 4,
            kind: Kind::ModelPicture,
            place: Place::Unplaced,
            sampling: Sampling::Linear,
            border,
            layer: 0,
            origin: [0; 2],
            size: [side; 2],
            cells: Cells::Grid([side.trailing_zeros() + 1, 1]),
            keepers: 0,
        })
        .collect::<Vec<_>>();
    ModelAssets::new(
        Shelf::default(),
        &catalogue::write(256, [0; 2], &entries, &[]),
    )
    .map_err(|e| format!("{e:?}"))
}

fn post(census: &mut Census, order: &mut Vec<u8>) {
    if !order.is_empty() {
        for lit in [false, true] {
            let mut p = order.iter().copied().fold(Post::new(), add_effect);
            if lit {
                p = p.lit();
            }
            let code: String = order.iter().map(|i| char::from(b'0' + i)).collect();
            census.producer(&format!("post-{code}-{}", u8::from(lit)), p);
        }
    }
    for i in 0..4 {
        if !order.contains(&i) {
            order.push(i);
            post(census, order);
            order.pop();
        }
    }
}
