//! The step case of the painter's `tests/steps.rs` as a WebAssembly module with no imports,
//! which the browser check instantiates in a page and calls. `painter_steps`
//! returns the submissions a list `rows` deep took, after asserting the law
//! (a failed assertion traps); `waits` is never called, and does not compile
//! where the painter has a call that waits inside a turn.
#[allow(dead_code)]
#[path = "../../tests/support/steps.rs"]
mod steps;

#[unsafe(no_mangle)]
pub extern "C" fn painter_steps(rows: u32) -> u32 {
    steps::law(rows).submissions
}

#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn waits() {
    let mut d = steps::ready(1);
    let mut painter = exact_gpu_painter::Painter::new(
        exact_gpu_device::ShaderKey([0; 32]),
        16,
        exact_gpu_device::SubmissionId(10),
    );
    steps::no_waiting_calls(&mut painter, &mut d);
}
