use crate::sha256;
use exact_gpu_device::{ShaderEntryReflection, ShaderReflection, Stages};

/// Descriptor set and binding numbers are the reflected WGSL group and binding.
pub const VULKAN_SHADER_ABI: &str = "vulkan-1.1/spirv-1.3/naga-30.0.2/spirv-tools-2025.1/restrict/negative-viewport/wgsl-invariance";

const MAGIC: u32 = 0x0723_0203;
const VERSION: u32 = 0x0001_0300;
/// The capabilities the bake lets the translator declare.
const CAPABILITIES: [u32; 5] = [1, 43, 44, 50, 51];

/// Checks the shape of a SPIR-V module before any driver sees it: the header, that every
/// instruction's word count is positive and within the module, that it declares only the
/// bake's capabilities and extended instruction set, and that each reflected entry point is
/// declared with its stage. The pinned validator's other rules are established by the bake.
fn instructions(words: &[u32], reflection: &ShaderReflection) -> Result<(), String> {
    let malformed = |what: &str| {
        Err(format!(
            "malformed SPIR-V: {what}; fix: run the Vulkan bake"
        ))
    };
    if words.len() < 5 || words[..2] != [MAGIC, VERSION] || words[3] == 0 || words[4] != 0 {
        return malformed("header");
    }
    let mut entries = Vec::new();
    let mut i = 5;
    while i < words.len() {
        let count = (words[i] >> 16) as usize;
        let opcode = words[i] & 0xffff;
        if count == 0 || count > words.len() - i {
            return malformed("instruction word count");
        }
        let operands = &words[i + 1..i + count];
        let text = |words: &[u32]| {
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let end = bytes.iter().position(|&b| b == 0)?;
            String::from_utf8(bytes[..end].to_vec()).ok()
        };
        match opcode {
            17 if !operands.first().is_some_and(|c| CAPABILITIES.contains(c)) => {
                return malformed("capability");
            }
            11 if operands.len() < 2 || text(&operands[1..]).as_deref() != Some("GLSL.std.450") => {
                return malformed("extended instruction set");
            }
            15 if operands.len() < 3 || ![0, 4].contains(&operands[0]) => {
                return malformed("entry point");
            }
            15 => entries.push((operands[0], text(&operands[2..]))),
            _ => {}
        }
        i += count;
    }
    // Execution models: vertex 0, fragment 4.
    let declared = |e: &ShaderEntryReflection| {
        let model = if e.stage == Stages::Vertex { 0 } else { 4 };
        entries.contains(&(model, Some(e.name.clone())))
    };
    if !reflection.entries.iter().all(declared) {
        return malformed("an entry point the reflection names is missing");
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BakedVulkanShader {
    pub reflection: ShaderReflection,
    pub vertex_layouts: Vec<[u8; 32]>,
    pub manifest_sha256: [u8; 32],
    pub words: Vec<u32>,
}

impl BakedVulkanShader {
    pub fn digest(&self) -> [u8; 32] {
        let mut record = b"exact-vulkan-shader-v1\0".to_vec();
        let put_count =
            |record: &mut Vec<u8>, n: usize| record.extend_from_slice(&(n as u64).to_le_bytes());
        record.extend_from_slice(VULKAN_SHADER_ABI.as_bytes());
        record.push(0);
        record.extend_from_slice(&self.reflection.key.0);
        let words: Vec<u8> = self.words.iter().flat_map(|w| w.to_le_bytes()).collect();
        record.extend_from_slice(&sha256(&words));
        put_count(&mut record, self.vertex_layouts.len());
        for layout in &self.vertex_layouts {
            record.extend_from_slice(layout);
        }
        put_count(&mut record, self.reflection.entries.len());
        for entry in &self.reflection.entries {
            put_count(&mut record, entry.name.len());
            record.extend_from_slice(entry.name.as_bytes());
            record.push(entry.stage as u8);
            put_count(&mut record, entry.vertex_inputs.len());
            for input in &entry.vertex_inputs {
                record.extend_from_slice(&input.to_le_bytes());
            }
            put_count(&mut record, entry.bindings.len());
            for binding in &entry.bindings {
                record.extend_from_slice(&binding.group.to_le_bytes());
                record.extend_from_slice(&binding.binding.to_le_bytes());
                record.push(binding.visibility as u8);
                record.push(binding.kind as u8);
                record.extend_from_slice(&binding.min_binding_size.to_le_bytes());
            }
        }
        sha256(&record)
    }

    pub fn verify(&self) -> Result<(), String> {
        instructions(&self.words, &self.reflection)?;
        if self.vertex_layouts.is_empty()
            || !self.vertex_layouts.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err("unordered or empty Vulkan vertex layouts; fix: rebake".into());
        }
        for entry in &self.reflection.entries {
            let slot = |b: &exact_gpu_device::ShaderBindingReflection| (b.group, b.binding);
            if entry.name.is_empty()
                || entry.name.as_bytes().contains(&0)
                || entry.stage == Stages::VertexFragment
                || entry.bindings.iter().any(|b| b.visibility != entry.stage)
                || !entry.bindings.windows(2).all(|w| slot(&w[0]) < slot(&w[1]))
            {
                return Err("invalid Vulkan stage map; fix: rebake".into());
            }
        }
        if self.manifest_sha256 != self.digest() {
            return Err("Vulkan manifest SHA-256 mismatch; fix: load the matching bake".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
