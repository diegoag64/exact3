use exact_game_render_core::*;
use exact_gpu_device::{AddressMode, Capabilities, Command, Filter, Format};

struct Pool {
    pixels: [Vec<u8>; 2],
}
impl Producer for Pool {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("mip-pool");
        r.shader("@vertex fn v(@builtin(vertex_index) i:u32)->@builtin(position) vec4f{return vec4f(f32(i),0,0,1);}@fragment fn f()->@location(0) vec4f{return vec4f(1);}");
        r.pipeline(Pipeline::new(Role::Color, "v", &[]).fragment("f"));
        r.mip_array(0, "model-pool", [4, 4], 2, Format::Rgba8UnormSrgb, 3);
        r.sampler_address(1, Filter::Linear, AddressMode::Repeat, Filter::Linear);
    }
    fn sync(&mut self, _: &Changes<'_>, _: &mut Records<'_>) {}
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
    fn layer(&mut self, _: u32, layer: u32) -> &mut [u8] {
        &mut self.pixels[layer as usize]
    }
}

#[test]
fn a_mip_write_and_rebuild_keep_the_level_layer_colour_space_and_sampler() {
    let mut renderer = Renderer::new(Capabilities::default(), 1, 1);
    renderer.add(Pool {
        pixels: [vec![0; 84], vec![0; 84]],
    });
    let colour = [32, 64, 128, 255].repeat(4);
    renderer.write_layer_mip("model-pool", 1, 1, [0, 0, 2, 2], &colour);
    let frame = renderer.upload();
    assert!(frame.commands.iter().any(|c| matches!(c, Command::CreateMipTexture(_, d, 3) if d.format == Format::Rgba8UnormSrgb && d.layers == 2)));
    assert!(frame.commands.iter().any(|c| matches!(c, Command::CreateSampler(_, d) if d.address == AddressMode::Repeat && d.mipmap == Filter::Linear)));
    assert!(has_colour(&frame, &colour));
    assert!(renderer.upload().commands.is_empty());
    renderer.rebuild(2);
    let replay = renderer.upload();
    assert!(has_colour(&replay, &colour));
    let written: u32 = replay
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::WriteTexture(_, _, b, _, _) | Command::WriteTextureMip(_, _, b, _, _, _) => {
                Some(b.length)
            }
            _ => None,
        })
        .sum();
    assert_eq!(written, 168);
}

fn has_colour(frame: &exact_gpu_device::Frame, colour: &[u8]) -> bool {
    frame.commands.iter().any(|c| match c {
        Command::WriteTextureMip(_, r, b, _, 1, 1) if r.width == 2 && r.height == 2 => {
            &frame.bytes[b.offset as usize..(b.offset + b.length) as usize] == colour
        }
        _ => false,
    })
}
