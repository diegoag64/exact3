mod action;
#[path = "button_slot.rs"]
mod composer;

fn main() {
    composer::register();
    println!("{}", action::pressed());
}
