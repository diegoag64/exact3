//! Per-column occupancy and debug-only CoW copy attribution (LLP 1183.020 P1).

#[cfg(debug_assertions)]
use std::cell::Cell;

/// Per-column copy and write counters (development builds only; LLP 1183.020 P1).
#[cfg(debug_assertions)]
#[derive(Default)]
pub(crate) struct ColumnCounters {
    pub(crate) pages_copied: Cell<u64>,
    pub(crate) bytes_copied: Cell<u64>,
    pub(crate) rows_written: Cell<u64>,
    pub(crate) copied_subpages_64: Cell<u64>,
}

/// Per-column occupancy and CoW copy attribution snapshot (LLP 1183.020 P1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnStats {
    pub id: u64,
    pub name: &'static str,
    pub class: crate::Class,
    pub row_bytes: usize,
    pub page_rows: usize,
    pub live_rows: usize,
    pub allocated_pages: usize,
    pub page_slots: usize,
    pub pages_copied: u64,
    pub bytes_copied: u64,
    pub rows_written: u64,
    pub copied_subpages_64: u64,
}

impl ColumnStats {
    /// Fraction of allocated page slots holding live rows (`1.0` when empty).
    pub fn occupancy(&self) -> f32 {
        let cap = self.allocated_pages * self.page_rows;
        if cap == 0 {
            1.0
        } else {
            self.live_rows as f32 / cap as f32
        }
    }

    /// Ratio of row bytes CoW-copied to row bytes written (`0.0` when no writes or ZST).
    pub fn copy_amplification(&self) -> f32 {
        let written_bytes = self.rows_written.saturating_mul(self.row_bytes as u64);
        if written_bytes == 0 || self.bytes_copied == 0 {
            0.0
        } else {
            self.bytes_copied as f32 / written_bytes as f32
        }
    }

    /// Measured bytes that would have been copied under `page_rows(64)` for copied
    /// 512-row pages (LLP 1183.020 P1).
    pub fn projected_64_row_bytes(&self) -> Option<u64> {
        if self.page_rows == 512 && self.pages_copied > 0 && self.copied_subpages_64 > 0 {
            Some(
                self.copied_subpages_64
                    .saturating_mul(64)
                    .saturating_mul(self.row_bytes as u64),
            )
        } else {
            None
        }
    }
}
