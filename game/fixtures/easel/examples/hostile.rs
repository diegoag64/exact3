//! `hostile <baked> <out>`: writes each case of what a host must refuse
//! (`exact_game_easel::hostile`) into `<out>/<case>`, for the page's check.
fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let [baked, out] = &argv[..] else {
        panic!("usage: hostile <baked> <out>");
    };
    exact_game_easel::hostile::write(baked.as_ref(), out.as_ref()).expect("the cases are written");
}
