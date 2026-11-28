use crate::gltf::model_fault;
use crate::gltf_accessor::Accessor;
use crate::gltf_json::Json;
use crate::gltf_motion::no;
use crate::Fault;
use exact_game_asset::model::MAX_BYTES;

pub(crate) struct Budget {
    used: usize,
    pub limit: usize,
    #[cfg(debug_assertions)]
    pub allocated: usize,
}
impl Budget {
    pub fn new(base: usize) -> Self {
        Self {
            used: base,
            limit: MAX_BYTES,
            #[cfg(debug_assertions)]
            allocated: 0,
        }
    }
    fn charge(&mut self, count: usize, stride: usize, location: &str) -> Result<(), Fault> {
        self.used = count.checked_mul(stride).and_then(|n| self.used.checked_add(n))
            .filter(|n| *n <= self.limit).ok_or_else(|| no(
                "A-model-animation-limit", location,
                "animation data exceeds the 128 MiB model limit; split the model or remove unused nodes and keys",
            ))?;
        Ok(())
    }
    pub fn preflight(&mut self, json: &Json, bin: &[u8], nodes: usize) -> Result<(), Fault> {
        self.charge(0, 1, "animations")?;
        for (a, animation) in json
            .get("animations")
            .optional_list()
            .map_err(model_fault)?
            .iter()
            .enumerate()
        {
            let location = format!("animations[{a}]");
            self.charge(nodes, 24, &location)?;
            self.charge(1, 24, &location)?;
            let name = animation
                .get("name")
                .text()
                .map_err(|w| no("A-model-clip-name", &location, w))?;
            self.charge(name.len(), 1, &location)?;
            let samplers = animation.get("samplers").list().map_err(model_fault)?;
            for (c, channel) in animation
                .get("channels")
                .list()
                .map_err(model_fault)?
                .iter()
                .enumerate()
            {
                let s = channel.get("sampler").index().map_err(model_fault)?;
                let location = format!("{location}.channels[{c}].samplers[{s}]");
                let sampler = samplers
                    .get(s)
                    .ok_or_else(|| no("A-model-sampler", &location, "missing sampler"))?;
                let index = sampler
                    .get("input")
                    .index()
                    .map_err(|w| no("A-model-keys", &location, w))?;
                let input = Accessor::read(json, bin, index)
                    .map_err(|w| no("A-model-keys", &location, w))?;
                self.charge(input.count, 56, &location)?;
            }
            for marker in animation
                .get("extras")
                .get("exact")
                .get("markers")
                .optional_list()
                .map_err(model_fault)?
            {
                self.charge(1, 24, &location)?;
                self.charge(
                    marker
                        .get("name")
                        .text()
                        .map_err(|w| no("A-model-marker", &location, w))?
                        .len(),
                    1,
                    &location,
                )?;
            }
        }
        Ok(())
    }
}
