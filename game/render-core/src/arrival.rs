//! Fixed geometry and shared payload records written when an asset arrives.

use crate::producer::{GeometryId, PayloadId, Registrar};
use crate::records::Geometry;
use crate::{Renderer, VertexFormat};

pub(crate) trait GeometryArrival {
    fn replay(
        &self,
        vertices: &mut crate::mirror::Mirror,
        indices: Option<&mut crate::mirror::Mirror>,
    );
    fn remember(&mut self, which: usize, first: u32, count: u32);
}
#[derive(Default)]
struct Ranges([Vec<(u32, u32)>; 2]);
impl GeometryArrival for Ranges {
    fn replay(
        &self,
        vertices: &mut crate::mirror::Mirror,
        indices: Option<&mut crate::mirror::Mirror>,
    ) {
        for &(start, end) in &self.0[0] {
            vertices.mark_range(start, end);
        }
        if let Some(indices) = indices {
            for &(start, end) in &self.0[1] {
                indices.mark_range(start, end);
            }
        }
    }
    fn remember(&mut self, which: usize, first: u32, count: u32) {
        if count == 0 {
            return;
        }
        let ranges = &mut self.0[which];
        let mut end = first + count;
        let mut first = first;
        let at = ranges.partition_point(|r| r.1 < first);
        while at < ranges.len() && ranges[at].0 <= end {
            let old = ranges.remove(at);
            first = first.min(old.0);
            end = end.max(old.1);
        }
        ranges.insert(at, (first, end));
    }
}

impl Registrar<'_> {
    /// Reserves a shared payload before synchronization. Its index is stable
    /// across instances and device rebuilds; arrival may fill it later.
    pub fn payload_record(&mut self, bytes: &[u8]) -> PayloadId {
        let r = &mut self.registered;
        if bytes.len() != r.payload || r.payload == 0 {
            crate::refusal::payload_size(r.name, bytes.len(), r.payload);
        }
        r.arrival = true;
        let payloads = r
            .initial
            .get_or_insert_with(|| Box::new(crate::records::Payloads::new(r.payload)));
        payloads.take(bytes, r.owner, r.renderer).0
    }

    /// Places geometry from catalogue counts. It is allocated but uploaded
    /// only when written. Refuses empty geometry and lengths outside u32 bytes.
    pub fn geometry_capacity(
        &mut self,
        layout: &[VertexFormat],
        vertices: u32,
        indices: u32,
    ) -> GeometryId {
        let stride: u64 = layout.iter().map(|f| crate::records::bytes_of(*f)).sum();
        let size = stride * u64::from(vertices);
        if size > u64::from(u32::MAX) || indices > u32::MAX / 4 || indices == 0 {
            crate::refusal::geometry_empty_indices(self.registered.name);
        }
        let id = self.geometry(
            layout,
            vec![0; size as usize],
            Some(vec![0; indices as usize]),
        );
        let g = &mut self.registered.geometry[id.0 as usize];
        self.registered.arrival = true;
        g.arrival = Some(Box::<Ranges>::default());
        g.vertices.take();
        g.indices.as_mut().expect("indexed capacity").take();
        id
    }
}

impl Renderer {
    /// Wakes views after an arrival changes which registered batches are drawn.
    /// This writes no instance record or payload.
    pub fn asset_ready(&mut self) {
        self.epoch += 1;
    }

    fn asset_geometry(&mut self, id: GeometryId) -> &mut Geometry {
        if id.2 != self.identity {
            crate::refusal::foreign_renderer();
        }
        &mut self.slots[id.1 as usize].registered.geometry[id.0 as usize]
    }

    /// Writes complete vertices at the registered place, refusing a foreign
    /// handle, wrong stride or a range outside the capacity.
    pub fn write_vertices(&mut self, id: GeometryId, first: u32, bytes: &[u8]) {
        let g = self.asset_geometry(id);
        let m = &mut g.vertices;
        let stride = m.stride();
        if !bytes.len().is_multiple_of(stride)
            || u64::from(first) + (bytes.len() / stride) as u64 > u64::from(m.len())
        {
            crate::refusal::vertices_range("asset", bytes.len(), first, m.len());
        }
        let marked = m.set_slice(first, bytes);
        g.remember(0, first, (bytes.len() / stride) as u32);
        self.counters.bytes_uploaded += marked;
        self.gpu.external = true;
        self.epoch += 1;
    }

    /// Writes indices into their fixed capacity. A rewritten range invalidates
    /// cached vertex bounds before any subsequent draw is checked.
    pub fn write_indices(&mut self, id: GeometryId, first: u32, values: &[u32]) {
        let g = self.asset_geometry(id);
        let count = g.vertices.len();
        if let Some(highest) = values.iter().copied().find(|i| *i >= count) {
            crate::refusal::geometry_index("asset", highest, count);
        }
        let Some(m) = &mut g.indices else {
            crate::refusal::geometry_empty_indices("asset")
        };
        if u64::from(first) + values.len() as u64 > u64::from(m.len()) {
            crate::refusal::vertices_range("asset indices", values.len() * 4, first, m.len());
        }
        let marked = m.write_run(first, values.len() as u32, |out| {
            for (to, value) in out.chunks_exact_mut(4).zip(values) {
                to.copy_from_slice(&value.to_le_bytes());
            }
        });
        g.remember(1, first, values.len() as u32);
        g.reaches.borrow_mut().clear();
        self.counters.bytes_uploaded += marked;
        self.gpu.external = true;
        self.epoch += 1;
    }

    /// Fills a shared payload allocated at registration, with no instance
    /// allocation. Refuses a foreign or freed handle or a different row size.
    pub fn write_payload(&mut self, id: PayloadId, bytes: &[u8]) {
        if id.renderer != self.identity {
            crate::refusal::foreign_renderer();
        }
        let s = &mut self.slots[id.owner as usize];
        if bytes.len() != s.registered.payload {
            crate::refusal::payload_size(s.registered.name, bytes.len(), s.registered.payload);
        }
        if s.store.payloads.named(id).is_none() {
            crate::refusal::unheld_payload(s.registered.name, id.index);
        }
        self.counters.bytes_uploaded += s.store.payloads.mirror.set(id.index, bytes);
        self.counters.payloads_written += 1;
        self.gpu.external = true;
        self.epoch += 1;
    }
}
