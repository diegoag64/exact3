mod scene;

fn main() {
    println!("{:#018x} {:#018x}", scene::digest(), scene::swept::digest());
}
