#![cfg(debug_assertions)]
#[path = "model_setup/mod.rs"]
mod setup;

#[test]
fn hostile_picture_layers_refuse_before_model_setup() {
    println!("model-setup-verdicts={:016x}", setup::verdicts());
}
