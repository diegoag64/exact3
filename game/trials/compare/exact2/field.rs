//! Offscreen forest field drawn by the model renderer.
use super::*;
use exact_game::{Camera, DirectionalLight, Quat, Shadows};
use forest_logic::forest::{self, Tree};

const TREES: u32 = 250_000;
struct Field;

fn eye(tick: u64) -> Transform {
    let x = tick as f32 * 0.05;
    let y = forest::height(x, 0.0);
    Transform::at(x, y + 12.0, 11.0).looking_at(Vec3::new(x, y, -1.5), Vec3::Y)
}

impl Game for Field {
    const ID: &'static str = "field-250k-forest";
    type Args = CubesArgs;
    fn setup(w: &mut World, _: &CubesArgs) {
        w.reseed(7);
        forest::grow(w, TREES, false, false);
        let ground = w.named("terrain").expect("terrain");
        w.despawn(ground);
        w.spawn_named(
            "camera",
            (
                eye(0),
                Camera {
                    far: 400.,
                    ..Default::default()
                },
            ),
        );
        w.spawn((
            Transform::at(30., 60., 20.).looking_at(Vec3::ZERO, Vec3::Y),
            DirectionalLight::default(),
        ));
        w.insert_resource(Shadows::default());
    }
    fn tick(w: &mut World, _: &Input, args: &CubesArgs) {
        for (_, (_, t)) in w
            .query::<(&Tree, &mut Transform)>()
            .iter()
            .take(args.scene as usize)
        {
            t.rotation = (Quat::from_rotation_y(0.01) * t.rotation).normalize();
        }
        let camera = w.named("camera").expect("camera");
        // The callback sees the completed tick before the one it is advancing.
        let next = eye(w.tick() + 1);
        *w.get_mut::<Transform>(camera).expect("camera pose") = next;
    }
}

pub fn cell(movers: u32, probe: bool) -> Result<(), String> {
    if !matches!(movers, 0 | 16) {
        return Err("choose zero or sixteen movers".into());
    }
    let gpu = fixture::device()?;
    eprintln!("adapter: {:?}", gpu.adapter.get_info());
    let mut sim = Sim::<Field>::new(CubesArgs {
        n: TREES,
        scene: movers,
    })
    .map_err(|e| format!("{e:?}"))?;
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer =
        FrameRenderer::<true>::with_samples(&gpu.device, &gpu.queue, format, SceneSamples::One);
    renderer
        .prepare_model(
            "pine.model",
            sim.world()
                .model("pine.model")
                .ok_or("missing generated pine")?,
        )
        .map_err(|e| format!("{e:?}"))?;
    renderer.count_culled(probe);
    let texture = |(w, h)| {
        gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("field"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    };
    let (target, fence) = (texture(SIZE), texture((1, 1)));
    let view = target.create_view(&Default::default());
    let mut feed = Feed::default();
    feed.feed(sim.world(), &mut renderer)
        .map_err(|e| format!("{e:?}"))?;
    sim.advance(0., Clock::Live);
    let mut before = Vec::new();
    for tick in 1..=400 {
        let elapsed = Instant::now();
        let process = clocks::process();
        let start = cpu();
        let mut presented = 0;
        let ran = sim.advance_with(tick as f64 * TICK, Clock::Live, |w, _| {
            presented = cpu();
            feed.feed(w, &mut renderer).expect("feed field");
        });
        assert_eq!(ran, 1);
        let mut input = feed.frame(sim.world(), 1., SIZE.0 as f32 / SIZE.1 as f32);
        if probe && tick == 100 {
            input.environment.background = Some(exact_game::Color([1., 0., 1.]));
        }
        if probe && tick >= 100 {
            paired_draw::paired::field_projection(
                tick,
                (input.proj * input.view).to_cols_array(),
                false,
            );
        }
        let stats = renderer.draw(&view, SIZE, &input);
        let submitted = cpu();
        let process = clocks::process() - process;
        let wait = Instant::now();
        fixture::read(&gpu, &fence)?;
        let wait = wait.elapsed().as_nanos();
        let elapsed = elapsed.elapsed().as_nanos();
        if probe && matches!(tick, 99 | 100) {
            let now: Vec<_> = sim
                .world()
                .query::<(&Tree, &Transform)>()
                .iter()
                .map(|(_, (_, t))| t.rotation)
                .collect();
            assert_eq!(now.len(), TREES as usize);
            if tick == 99 {
                before = now;
            } else {
                assert_eq!(
                    before.iter().zip(now).filter(|(a, b)| **a != *b).count(),
                    movers as usize
                );
                let rgba = fixture::read(&gpu, &target)?.data;
                let background = rgba
                    .chunks_exact(4)
                    .max_by_key(|p| i32::from(p[0]) + i32::from(p[2]) - 2 * i32::from(p[1]))
                    .unwrap();
                let mask = rgba
                    .chunks_exact(4)
                    .map(|p| u8::from(p != background))
                    .collect::<Vec<_>>();
                paired_draw::paired::field_coverage(&mask)?;
            }
        }
        if probe && (tick == 100 || paired_draw::paired::snapshot(tick)) {
            let (source, size) = renderer.field_poses();
            let bytes = paired_draw::read_buffer(&gpu, source, 0, size)?;
            for (i, (e, _)) in sim.world().query::<(&Tree,)>().iter().enumerate() {
                paired_draw::paired::pose(
                    tick,
                    i as u32,
                    std::array::from_fn(|k| {
                        f32::from_bits(paired_draw::paired::word(
                            &bytes,
                            e.index() as usize * 10 + k,
                        ))
                    }),
                );
            }
        }
        if tick > 100 {
            if probe {
                let [camera, a, b, c] = renderer.culled().ok_or("missing field counts")?;
                if camera == 0 || a + b + c == 0 || stats.instances != u64::from(TREES) {
                    return Err(format!(
                        "field retained {}, drew {camera} {a} {b} {c}",
                        stats.instances
                    ));
                }
                assert_eq!(renderer.culled_triangles(), Some(camera * 50));
                println!("field {tick} {} {camera} {a} {b} {c}", stats.instances);
            } else {
                println!(
                    "sample {tick} {} {} {process} {elapsed} {wait}",
                    presented - start,
                    submitted - presented
                );
            }
        }
    }
    Ok(())
}
