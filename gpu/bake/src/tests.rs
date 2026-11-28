use super::{metal::translate, reflect::Shader};
use exact_gpu_device::{BindingKind, VertexLayout, VertexStep};

#[test]
fn size_words_match_the_emitted_msl_struct() {
    let shader = Shader::parse(
        "
@group(0) @binding(7) var<storage,read> last_slot: array<f32>;
@group(0) @binding(1) var<storage,read> first_slot: array<f32>;
@vertex fn v(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
    return vec4f(last_slot[i]+first_slot[i]);
}",
    )
    .unwrap();
    let layouts = vec![
        VertexLayout {
            stride: 8,
            step: VertexStep::Vertex,
            attributes: vec![]
        };
        2
    ];
    let (sources, stages) = translate(&shader, &layouts).unwrap();
    let [msl] = &sources[..] else {
        panic!("one entry, one source")
    };
    let members = msl
        .split_once("struct _mslBufferSizes {")
        .unwrap()
        .1
        .split_once("};")
        .unwrap()
        .0;
    let fields: Vec<_> = members.split_whitespace().collect();
    assert_eq!(
        fields,
        [
            "uint",
            "size0;",
            "uint",
            "size1;",
            "uint",
            "buffer_size29;",
            "uint",
            "buffer_size28;"
        ]
    );
    assert_eq!(
        stages[0].pack_sizes_buffer(|slot| u64::from(slot) * 16),
        [16, 0, 464, 448]
    );
    assert!(msl.contains("[[buffer(30)]]"));
    assert!(msl.contains("_buffer_sizes.buffer_size29 / 8"));
}

fn sampled(kind: &str) -> String {
    format!(
        "@group(0) @binding(3) var tex: texture_2d<{kind}>;
         @fragment fn f() -> @location(0) vec4f {{
             return vec4f(textureLoad(tex, vec2i(0), 0));
         }}"
    )
}
type Classify = fn(naga::AddressSpace, &naga::TypeInner, u32) -> Option<(BindingKind, u64)>;
/// Whether `classify` refuses the integer sampled textures and keeps the float one.
fn refuses_integer_kinds(classify: Classify) -> bool {
    ["f32", "u32", "i32"].into_iter().all(|kind| {
        let module = naga::front::wgsl::parse_str(&sampled(kind)).unwrap();
        let (_, var) = module.global_variables.iter().next().unwrap();
        let class = classify(var.space, &module.types[var.ty].inner, 0);
        (kind == "f32") == (class == Some((BindingKind::Texture, 0)))
    })
}
/// The seed: a reflection that guesses a float texture for every sampled kind.
#[test]
fn seeded_a_reflection_that_guesses_float_for_every_sampled_kind_is_refused() {
    assert!(refuses_integer_kinds(super::reflect::binding_kind));
    let guess: Classify = |space, ty, size| match ty {
        naga::TypeInner::Image {
            dim,
            arrayed,
            class: naga::ImageClass::Sampled { multi, .. },
        } => {
            let float = naga::TypeInner::Image {
                dim: *dim,
                arrayed: *arrayed,
                class: naga::ImageClass::Sampled {
                    kind: naga::ScalarKind::Float,
                    multi: *multi,
                },
            };
            super::reflect::binding_kind(space, &float, size)
        }
        _ => super::reflect::binding_kind(space, ty, size),
    };
    assert!(!refuses_integer_kinds(guess));
}
#[test]
fn sampled_integer_textures_are_refused_at_their_binding() {
    for kind in ["u32", "i32"] {
        let wgsl = sampled(kind);
        let err = super::reflect::reflect_wgsl(&wgsl).unwrap_err();
        assert!(
            err.contains(if kind == "u32" { "Uint" } else { "Sint" }),
            "{err}"
        );
        assert!(
            err.contains("unsupported resource at group 0 binding 3"),
            "{err}"
        );
    }
}
