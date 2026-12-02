//! The ordinary view/sync callback split at the post-present tick boundary.
use super::*;
use crate::cubes::Spin;
use crate::frame::paired::{self, Driver, Row};
use crate::frame::DrawnCubes;
use exact_game_core::{math::Quat, Transform};

pub fn paired_cell(args: DrawnArgs, probe: bool, lit: bool, cull: bool) -> Result<(), String> {
    let sim = if lit {
        Sim::new::<DrawnCubes<true, true>>(args, SEED, Identity::default())
    } else {
        Sim::new::<DrawnCubes<true>>(args, SEED, Identity::default())
    }
    .map_err(|e| format!("register the cube scene: {e:?}"))?;
    let mut scene = Scene::with_sim(sim, SIZE, lit, None, |r| {
        if lit {
            crate::frame::lit::producers(r, SIDE, cull);
        } else {
            r.add(cube(SIDE));
        }
    })?;
    println!("path {}", if lit { "lit" } else { "unlit" });
    let adapter = scene.device.adapter();
    println!("cell {} {}", args.cubes.n, args.turning.name());
    println!(
        "adapter {:?} {} {} {}",
        adapter.backend, adapter.vendor, adapter.device, adapter.name
    );
    let desc = &scene.target_desc;
    assert_eq!(desc.samples, SampleCount::One);
    println!(
        "target {} {} {:?} 1",
        desc.size.width, desc.size.height, desc.format
    );
    scene.renderer.advance(
        &mut scene.sim,
        &mut [&mut scene.view],
        0,
        &Settings::default(),
    );
    let inputs = probe.then(|| submitted::Inputs::new(lit));
    paired::run(
        &mut Capture {
            scene,
            inputs,
            field: None,
        },
        probe,
        args.cubes.n,
        SIZE[0] as usize,
        SIZE[1] as usize,
    )
}

struct Capture {
    field: Option<crate::frame::field_post::FieldCamera>,
    scene: Scene,
    inputs: Option<submitted::Inputs>,
}

impl Driver for Capture {
    type Rotation = Quat;
    fn tick(&self) -> u64 {
        self.scene.sim.tick().0
    }
    fn rotations(&self) -> Vec<Quat> {
        self.scene
            .sim
            .world()
            .query::<(&Spin, &Transform)>()
            .iter()
            .map(|(_, (_, t))| t.0.rotation)
            .collect()
    }
    fn picture(&mut self) -> Result<paired::Picture, String> {
        let depth = self.inputs.as_ref().and_then(|i| i.depth);
        Ok(paired::Picture {
            rgba: self.scene.texture_bytes(TARGET)?,
            reversed_depth: depth
                .map(|texture| self.scene.texture_bytes(texture))
                .transpose()?,
        })
    }
    fn frame(&mut self, probe: bool) -> Result<Row, String> {
        let scene = &mut self.scene;
        let settings = Settings::default();
        let renderer = &mut scene.renderer;
        let mut post_present = 0;
        let elapsed = Instant::now();
        let process = crate::frame::clocks::process();
        let start = cpu();
        scene
            .sim
            .advance_views(&mut [&mut scene.view], 1, &settings, &mut |sim, views| {
                post_present = cpu();
                let view = &mut views[0];
                sim.view(view, &settings);
                if let Some(camera) = &self.field {
                    camera.sample(view.camera().unwrap().0, SIZE);
                }
                renderer.sync(sim, &[view]);
            });
        let mut frame = scene
            .renderer
            .frame(&scene.sim, &scene.view, 1.0, scene.target());
        if let Some(inputs) = &mut self.inputs {
            inputs.prepare_coverage(scene.sim.tick().0, &mut frame);
        }
        scene.submitted += 1;
        scene.device.submit(SubmissionId(scene.submitted), &frame);
        let fence = Instant::now();
        let submitted = cpu();
        let process_cpu = crate::frame::clocks::process() - process;
        scene.wait()?;
        let completed = Instant::now();
        let mut row = Row {
            tick_cpu: post_present - start,
            draw_cpu: submitted - post_present,
            wait_ns: (completed - fence).as_nanos(),
            elapsed_ns: (completed - elapsed).as_nanos(),
            process_cpu,
            ..Row::default()
        };
        if probe {
            if let Some(inputs) = &mut self.inputs {
                inputs.observe(scene.sim.tick().0, &frame);
            }
            let (camera, _) = scene
                .view
                .camera()
                .ok_or("the frame needs its orbit camera")?;
            row.clip = *exact_game_render_core::ViewMath::of(camera, SIZE).matrix();
            row.draws = draws(&frame);
            row.upload = written(&frame);
            let mut pass = 0;
            for command in &frame.commands {
                if self.field.is_some() && matches!(command, Command::BeginRenderPass(_)) {
                    pass += 1;
                }
                if let Command::DrawIndexed(indices, _, instances) = command {
                    let count = u64::from(instances.end - instances.start);
                    if self.field.is_some() && pass <= 3 {
                        row.cascades[pass - 1] += count;
                        continue;
                    }
                    row.visible += count;
                    row.triangles += count * u64::from(indices.end - indices.start) / 3;
                }
            }
            row.retained = if self.field.is_some() {
                scene
                    .sim
                    .world()
                    .query::<&crate::frame::field::Pine>()
                    .iter()
                    .count() as u64
            } else {
                row.visible
            };
        }
        Ok(row)
    }
}

pub fn field_cell(movers: u32, probe: bool, cull: bool) -> Result<(), String> {
    use crate::frame::field;
    if !matches!(movers, 0 | 16) {
        return Err("choose zero or sixteen movers".into());
    }
    let sim = Sim::new::<field::Field>(movers, SEED, Identity::default())
        .map_err(|e| format!("{e:?}"))?;
    let camera = crate::frame::field_post::FieldCamera::default();
    let mut scene = Scene::with_sim(sim, SIZE, true, None, |r| {
        field::producers(r, cull, camera.clone())
    })?;
    scene.renderer.advance(
        &mut scene.sim,
        &mut [&mut scene.view],
        0,
        &Settings::default(),
    );
    let mut capture = Capture {
        scene,
        inputs: probe.then(submitted::Inputs::field),
        field: Some(camera),
    };
    let mut before = Vec::new();
    for tick in 1..=400 {
        let row = capture.frame(probe)?;
        assert_eq!(capture.tick(), tick);
        if probe && (tick == 99 || tick == 100) {
            let now: Vec<_> = capture
                .scene
                .sim
                .world()
                .query::<(&crate::frame::field::Pine, &Transform)>()
                .iter()
                .map(|(_, (_, t))| t.0.rotation)
                .collect();
            assert_eq!(now.len(), field::TREES as usize);
            if tick == 99 {
                before = now;
            } else {
                assert_eq!(
                    before.iter().zip(now).filter(|(a, b)| **a != *b).count(),
                    movers as usize
                );
                let inputs = capture.inputs.as_ref().unwrap();
                let depth = capture
                    .scene
                    .texture_bytes(inputs.depth.expect("camera depth"))?;
                let mask: Vec<_> = depth
                    .chunks_exact(4)
                    .map(|d| u8::from(d != [0; 4]))
                    .collect();
                paired::field_coverage(&mask)?;
                let culled = capture.scene.picture()?;
                capture.scene.renderer.keep_all(true);
                let all = capture.scene.picture()?;
                if culled != all {
                    return Err("field pixels differ with rejection disabled".into());
                }
                capture.scene.renderer.keep_all(false);
                println!("equal_pixels {}", culled.len() / 4);
            }
        }
        if tick > 100 {
            if probe {
                assert_eq!(row.retained, u64::from(field::TREES));
                assert_eq!(row.triangles, row.visible * 50);
                println!(
                    "field {tick} {} {} {} {} {}",
                    row.retained, row.visible, row.cascades[0], row.cascades[1], row.cascades[2]
                );
            } else {
                println!(
                    "sample {tick} {} {} {} {} {}",
                    row.tick_cpu, row.draw_cpu, row.process_cpu, row.elapsed_ns, row.wait_ns
                );
            }
        }
    }
    Ok(())
}
