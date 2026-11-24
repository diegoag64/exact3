#[cfg(debug_assertions)]
use super::summary_counted;
#[cfg(debug_assertions)]
use exact_game_core::data::{IndexFault, SortScratch};
#[cfg(debug_assertions)]
use exact_game_core::{
    components, Camera, Game, Identity, Input, Lens, Present, Read, Registration, Settings, Sim,
    Size, Transform, View, ViewId, ViewTick, World,
};
#[cfg(debug_assertions)]
use exact_game_render_core::{
    Batch, Changes, Draw, GeometryId, LookReport, Pass, Pipeline, PipelineId, Placed, Producer,
    Records, Registrar, Renderer, Reported, Role, ViewMath,
};
#[cfg(debug_assertions)]
use exact_gpu_device::{Capabilities, VertexFormat};

#[cfg(debug_assertions)]
#[derive(Clone, Debug, PartialEq)]
struct Mark;

#[cfg(debug_assertions)]
components! {
    looks: [Mark],
}

#[cfg(debug_assertions)]
struct EmptyGame;
#[cfg(debug_assertions)]
impl Game for EmptyGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_render_core::list())
            .list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(Transform(exact_game_core::math::Pose::IDENTITY));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, out: &mut Present, _: &Settings) {
        out.each::<Transform>(w, |_, _, o| {
            o.look(Mark);
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(
            exact_game_core::math::Pose::IDENTITY,
            Lens::orthographic(10.0),
        ));
    }
}

#[cfg(debug_assertions)]
struct OneRecord(Option<(PipelineId, GeometryId)>);
#[cfg(debug_assertions)]
impl Producer for OneRecord {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("one-record");
        r.look::<Mark>();
        r.shader(
            "@vertex fn vs(@location(0) p: vec2f) -> @builtin(position) vec4f { return vec4f(p, 0.0, 1.0); } \
             @fragment fn fs() -> @location(0) vec4f { return vec4f(1.0); }",
        );
        let layout = [VertexFormat::Float32x2];
        let geom = r.geometry(&layout, vec![0u8; 24], None);
        let pipe = r.pipeline(Pipeline::new(Role::Color, "vs", &layout).fragment("fs"));
        self.0 = Some((pipe, geom));
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, mark) in changes.of::<Mark>() {
            if mark.is_some() {
                out.set(owner, 0, Draw::new(0));
            } else {
                out.remove(owner, 0);
            }
        }
    }
    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (pipe, geom) = self.0.unwrap();
        pass.draw(Batch::new(pipe, geom));
    }
    fn report(&self, _: &ViewMath, out: &mut Reported<'_>) {
        out.each(|_| Some(Placed::new([0.0, 0.0, 1.0, 1.0], 0.5)));
    }
}

#[cfg(debug_assertions)]
fn template_report() -> LookReport {
    let mut sim = Sim::new::<EmptyGame>((), 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 1.0,
            height: 1.0,
        },
        1.0,
    );
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(OneRecord(None));
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    renderer.report(&sim, &view, 1.0)
}

#[cfg(debug_assertions)]
fn report_colours_descending_law(fault: IndexFault) -> Result<Vec<(u32, u64, u64)>, String> {
    let base = template_report();
    assert_eq!(base.seen.len(), 1);
    let mut readings = Vec::new();
    let mut sort = SortScratch::new();
    for n in [1_024u32, 8_192] {
        let mut report = base.clone();
        let sample = report.seen.pop().unwrap();
        report.seen.reserve(n as usize);
        for i in (0..n).rev() {
            let tint = [(i >> 16) as u8, (i >> 8) as u8, i as u8, 255];
            let mut seen = sample.clone();
            seen.placed = Placed::new([0.0, 0.0, 1.0, 1.0], 0.5).tint(tint);
            report.seen.push(seen);
        }
        let (_, colours, (comparisons, moves)) = summary_counted(report, &mut sort, fault);
        if colours.len() != n as usize {
            return Err(format!(
                "N = {n}: expected {n} distinct colours, got {}",
                colours.len()
            ));
        }
        for pair in colours.windows(2) {
            if pair[0].0 >= pair[1].0 {
                return Err(format!(
                    "N = {n}: colours out of order: {:?} >= {:?}",
                    pair[0].0, pair[1].0
                ));
            }
        }
        let work = comparisons + moves;
        let n_log_n = n as u64 * n.ilog2() as u64;
        // Predeclared bounds (W10): 2 descents per distinct tint (~2.9 N log2 N comparisons),
        // O(N) moves (< 1 N log2 N); total work <= 6 N log2 N, moves <= 2 N log2 N.
        let max_comparisons = 4 * n_log_n;
        let max_moves = 2 * n_log_n;
        let max_work = 6 * n_log_n;
        if comparisons > max_comparisons {
            return Err(format!(
                "N = {n}: {comparisons} comparisons exceed {max_comparisons} (4 * N log2 N)"
            ));
        }
        if moves > max_moves {
            return Err(format!(
                "N = {n}: {moves} moves exceed {max_moves} (2 * N log2 N)"
            ));
        }
        if work > max_work {
            return Err(format!(
                "N = {n}: total work {work} ({comparisons} cmp + {moves} moves) exceeds {max_work} (6 * N log2 N)"
            ));
        }
        readings.push((n, comparisons, moves));
    }
    Ok(readings)
}

#[cfg(debug_assertions)]
#[test]
fn report_distinct_colours_descending_stay_within_n_log_n_at_1024_and_8192() {
    let readings = report_colours_descending_law(IndexFault::None).unwrap();
    for (n, cmp, moves) in &readings {
        println!(
            "report.colours N={n}: comparisons={cmp} moves={moves} work={}",
            cmp + moves
        );
    }
    assert_eq!(readings.len(), 2);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_sorted_vector_report_colours_is_refused() {
    let error = report_colours_descending_law(IndexFault::SortedVec).unwrap_err();
    println!("report.colours seed refusal: {error}");
    assert!(error.contains("moves exceed"), "{error}");
}
