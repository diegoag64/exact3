use exact_gpu_device::*;

pub fn vertices() -> Vec<VertexLayout> {
    vec![VertexLayout {
        stride: 24,
        step: VertexStep::Vertex,
        attributes: vec![
            VertexAttribute {
                format: VertexFormat::Float32x3,
                offset: 0,
                location: 0,
            },
            VertexAttribute {
                format: VertexFormat::Float32x3,
                offset: 12,
                location: 1,
            },
        ],
    }]
}
