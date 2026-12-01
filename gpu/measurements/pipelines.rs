use exact_gpu_device::*;
pub fn pipelines(nonce: u64) -> Frame {
    let layout = Handle::new(0, 1);
    let mut frame = Frame {
        bytes: b"vsfs".to_vec(),
        commands: vec![Command::CreatePipelineLayout(layout, vec![])],
    };
    for i in 0..24 {
        let k = nonce.wrapping_add(i);
        let (a, b) = (k as u32, (k >> 32) as u32);
        let source = format!("fn value(x:u32)->f32 {{ return f32((x ^ {a}u) * 1664525u + {b}u) * 2.3283064e-10; }}
            @vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {{return vec4f(value(i),0,0,1);}}
            @fragment fn fs(@builtin(position) p:vec4f)->@location(0) vec4f {{return vec4f(value(u32(p.x)),0,0,1);}}");
        let range = ByteRange {
            offset: frame.bytes.len() as u32,
            length: source.len() as u32,
        };
        frame.bytes.extend_from_slice(source.as_bytes());
        let shader = Handle::new(i as u32, 1);
        frame.commands.push(Command::CreateShaderModule(
            shader,
            range,
            Default::default(),
        ));
        frame.commands.push(Command::CreateRenderPipeline(
            Handle::new(i as u32, 1),
            PipelineDesc {
                layout,
                shader,
                vertex_entry: ByteRange {
                    offset: 0,
                    length: 2,
                },
                fragment_entry: Some(ByteRange {
                    offset: 2,
                    length: 2,
                }),
                vertices: vec![],
                targets: vec![ColorTarget {
                    format: Format::Rgba8Unorm,
                    blend: None,
                    write_mask: 15,
                }],
                depth: None,
                topology: Topology::TriangleList,
                strip_index: None,
                samples: SampleCount::One,
                cull: Cull::None,
                front: FrontFace::Ccw,
            },
        ));
    }
    frame
}
