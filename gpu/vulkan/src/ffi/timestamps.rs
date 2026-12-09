//! Submission-owned Vulkan `VkQueryPool` FFI helpers (LLP 1232.001 D4).
use super::*;

pub(crate) struct QueryPool {
    raw: vk::QueryPool,
    capacity: u32,
    cx: Rc<Context>,
}

impl QueryPool {
    pub fn capacity(&self) -> u32 {
        self.capacity
    }
}

impl Drop for QueryPool {
    fn drop(&mut self) {
        // SAFETY: The owning submission completed or was never submitted.
        unsafe { self.cx.raw.destroy_query_pool(self.raw, None) };
        self.cx.count(false);
    }
}

impl Context {
    pub(crate) fn query_pool(self: &Rc<Self>, query_count: u32) -> Result<QueryPool> {
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(query_count);
        // SAFETY: `query_count` is positive and bounded by `MAX_TIMESTAMP_PASSES * 2`.
        let raw = unsafe { self.raw.create_query_pool(&info, None)? };
        self.count(true);
        Ok(QueryPool {
            raw,
            capacity: query_count,
            cx: self.clone(),
        })
    }

    pub(crate) fn read_timestamps(&self, pool: &QueryPool, query_count: u32) -> Result<Vec<u64>> {
        if query_count == 0 {
            return Ok(Vec::new());
        }
        let count = query_count.min(pool.capacity);
        let mut results = vec![0u64; count as usize];
        // SAFETY: Called only after the owning submission's fence/timeline signaled completion.
        unsafe {
            self.raw.get_query_pool_results(
                pool.raw,
                0,
                &mut results,
                vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT,
            )?;
        }
        Ok(results)
    }
}

impl Encoder {
    pub(crate) fn reset_query_pool(&self, pool: &QueryPool, query_count: u32) {
        let count = query_count.min(pool.capacity);
        // SAFETY: Called outside any render pass on an open primary command buffer.
        unsafe {
            self.cx
                .raw
                .cmd_reset_query_pool(self.cmd, pool.raw, 0, count)
        };
    }

    pub(crate) fn write_timestamp(
        &self,
        stage: vk::PipelineStageFlags,
        pool: &QueryPool,
        query: u32,
    ) {
        debug_assert!(query < pool.capacity);
        // SAFETY: `pool` was reset before recording and `query < pool.capacity`.
        unsafe {
            self.cx
                .raw
                .cmd_write_timestamp(self.cmd, stage, pool.raw, query);
        }
    }
}
