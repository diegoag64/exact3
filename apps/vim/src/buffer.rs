//! Authoritative Rust document buffer, undo/redo history, register, search, and
//! path-scoped file I/O for `apps/vim` (LLP 1211 D9).
//!
//! All document content lives in Rust so a JavaScript containment fault (OOM,
//! runaway timeout, or uncaught exception) cannot corrupt or lose the user's buffer.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
struct UndoSnap {
    lines: Vec<String>,
    row: usize,
    col: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Register {
    pub text: String,
    pub linewise: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub row: usize,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug)]
pub struct Buffer {
    pub lines: Vec<String>,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub register: Register,
    pub search_query: String,
    pub search_hits: Vec<SearchHit>,
    undo: Vec<UndoSnap>,
    redo: Vec<UndoSnap>,
}

impl Default for Buffer {
    fn default() -> Self {
        Self::from_text("", None)
    }
}

impl Buffer {
    pub fn from_text(text: &str, path: Option<PathBuf>) -> Self {
        let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
        if lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        for l in &mut lines {
            if l.ends_with('\r') {
                l.pop();
            }
        }
        Self {
            lines,
            path,
            dirty: false,
            register: Register::default(),
            search_query: String::new(),
            search_hits: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn open_file(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(Self::from_text("", Some(path.to_path_buf())));
        }
        let content =
            std::fs::read_to_string(path).map_err(|e| format!("open {}: {e}", path.display()))?;
        Ok(Self::from_text(&content, Some(path.to_path_buf())))
    }

    pub fn save(&mut self, target: Option<&Path>) -> Result<String, String> {
        let dest = match target {
            Some(p) => {
                self.path = Some(p.to_path_buf());
                p.to_path_buf()
            }
            None => self
                .path
                .clone()
                .ok_or_else(|| "E32: No file name".to_string())?,
        };
        let mut out = self.lines.join("\n");
        out.push('\n');
        std::fs::write(&dest, out.as_bytes())
            .map_err(|e| format!("write {}: {e}", dest.display()))?;
        self.dirty = false;
        Ok(format!(
            "\"{}\" {}L, {}B written",
            dest.display(),
            self.lines.len(),
            out.len()
        ))
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn line(&self, row: usize) -> &str {
        self.lines.get(row).map(String::as_str).unwrap_or("")
    }

    pub fn line_char_len(&self, row: usize) -> usize {
        self.line(row).chars().count()
    }

    pub fn clamp_pos(&self, row: usize, col: usize, insert_mode: bool) -> (usize, usize) {
        let r = row.min(self.lines.len().saturating_sub(1));
        let len = self.line_char_len(r);
        let c = if insert_mode {
            col.min(len)
        } else if len == 0 {
            0
        } else {
            col.min(len - 1)
        };
        (r, c)
    }

    fn snapshot_undo(&mut self, row: usize, col: usize) {
        self.undo.push(UndoSnap {
            lines: self.lines.clone(),
            row,
            col,
        });
        if self.undo.len() > 256 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn byte_index(s: &str, char_col: usize) -> usize {
        s.char_indices()
            .nth(char_col)
            .map(|(i, _)| i)
            .unwrap_or(s.len())
    }

    pub fn insert_text(&mut self, row: usize, col: usize, text: &str) {
        let (r, c) = self.clamp_pos(row, col, true);
        self.snapshot_undo(r, c);
        let b = Self::byte_index(&self.lines[r], c);
        self.lines[r].insert_str(b, text);
        self.dirty = true;
        self.refresh_search();
    }

    pub fn insert_newline(&mut self, row: usize, col: usize) {
        let (r, c) = self.clamp_pos(row, col, true);
        self.snapshot_undo(r, c);
        let b = Self::byte_index(&self.lines[r], c);
        let tail = self.lines[r].split_off(b);
        self.lines.insert(r + 1, tail);
        self.dirty = true;
        self.refresh_search();
    }

    pub fn backspace(&mut self, row: usize, col: usize) -> (usize, usize) {
        let (r, c) = self.clamp_pos(row, col, true);
        if c > 0 {
            self.snapshot_undo(r, c);
            let start = Self::byte_index(&self.lines[r], c - 1);
            let end = Self::byte_index(&self.lines[r], c);
            self.lines[r].replace_range(start..end, "");
            self.dirty = true;
            self.refresh_search();
            (r, c - 1)
        } else if r > 0 {
            self.snapshot_undo(r, c);
            let removed = self.lines.remove(r);
            let prev_len = self.line_char_len(r - 1);
            self.lines[r - 1].push_str(&removed);
            self.dirty = true;
            self.refresh_search();
            (r - 1, prev_len)
        } else {
            (r, c)
        }
    }

    pub fn delete_char(&mut self, row: usize, col: usize) {
        let (r, c) = self.clamp_pos(row, col, true);
        let len = self.line_char_len(r);
        if c < len {
            self.snapshot_undo(r, c);
            let start = Self::byte_index(&self.lines[r], c);
            let end = Self::byte_index(&self.lines[r], c + 1);
            let removed = self.lines[r][start..end].to_string();
            self.lines[r].replace_range(start..end, "");
            self.register = Register {
                text: removed,
                linewise: false,
            };
            self.dirty = true;
            self.refresh_search();
        }
    }

    pub fn replace_char(&mut self, row: usize, col: usize, ch: &str) {
        let (r, c) = self.clamp_pos(row, col, false);
        let len = self.line_char_len(r);
        if c < len {
            self.snapshot_undo(r, c);
            let start = Self::byte_index(&self.lines[r], c);
            let end = Self::byte_index(&self.lines[r], c + 1);
            self.lines[r].replace_range(start..end, ch);
            self.dirty = true;
            self.refresh_search();
        }
    }

    pub fn open_line_below(&mut self, row: usize) {
        let r = row.min(self.lines.len().saturating_sub(1));
        self.snapshot_undo(r, 0);
        self.lines.insert(r + 1, String::new());
        self.dirty = true;
        self.refresh_search();
    }

    pub fn open_line_above(&mut self, row: usize) {
        let r = row.min(self.lines.len().saturating_sub(1));
        self.snapshot_undo(r, 0);
        self.lines.insert(r, String::new());
        self.dirty = true;
        self.refresh_search();
    }

    pub fn yank_range(
        &mut self,
        sr: usize,
        sc: usize,
        er: usize,
        ec: usize,
        linewise: bool,
    ) -> String {
        let max_r = self.lines.len().saturating_sub(1);
        let sr = sr.min(max_r);
        let er = er.min(max_r).max(sr);
        if linewise {
            let text = self.lines[sr..=er].join("\n");
            let n = er - sr + 1;
            self.register = Register {
                text,
                linewise: true,
            };
            format!("{n} line{} yanked", if n == 1 { "" } else { "s" })
        } else if sr == er {
            let start = Self::byte_index(&self.lines[sr], sc);
            let end = Self::byte_index(&self.lines[sr], ec.max(sc));
            self.register = Register {
                text: self.lines[sr][start..end].to_string(),
                linewise: false,
            };
            "yanked".into()
        } else {
            let mut out = String::new();
            let s0 = Self::byte_index(&self.lines[sr], sc);
            out.push_str(&self.lines[sr][s0..]);
            for r in (sr + 1)..er {
                out.push('\n');
                out.push_str(&self.lines[r]);
            }
            out.push('\n');
            let e0 = Self::byte_index(&self.lines[er], ec);
            out.push_str(&self.lines[er][..e0]);
            self.register = Register {
                text: out,
                linewise: false,
            };
            "yanked".into()
        }
    }

    pub fn delete_range(
        &mut self,
        sr: usize,
        sc: usize,
        er: usize,
        ec: usize,
        linewise: bool,
        to_insert: bool,
    ) -> (usize, usize) {
        let max_r = self.lines.len().saturating_sub(1);
        let sr = sr.min(max_r);
        let er = er.min(max_r).max(sr);
        self.snapshot_undo(sr, sc);
        let _ = self.yank_range(sr, sc, er, ec, linewise);
        if linewise {
            if to_insert {
                self.lines.splice(sr..=er, [String::new()]);
                self.dirty = true;
                self.refresh_search();
                return (sr, 0);
            }
            self.lines.drain(sr..=er);
            if self.lines.is_empty() {
                self.lines.push(String::new());
            }
            self.dirty = true;
            self.refresh_search();
            let nr = sr.min(self.lines.len() - 1);
            return (nr, 0);
        }
        if sr == er {
            let start = Self::byte_index(&self.lines[sr], sc);
            let end = Self::byte_index(&self.lines[sr], ec.max(sc));
            self.lines[sr].replace_range(start..end, "");
        } else {
            let s0 = Self::byte_index(&self.lines[sr], sc);
            let e0 = Self::byte_index(&self.lines[er], ec);
            let tail = self.lines[er][e0..].to_string();
            self.lines[sr].truncate(s0);
            self.lines[sr].push_str(&tail);
            self.lines.drain((sr + 1)..=er);
        }
        self.dirty = true;
        self.refresh_search();
        self.clamp_pos(sr, sc, to_insert)
    }

    pub fn paste(&mut self, row: usize, col: usize, after: bool) -> (usize, usize) {
        if self.register.text.is_empty() && !self.register.linewise {
            return (row, col);
        }
        let (r, c) = self.clamp_pos(row, col, false);
        self.snapshot_undo(r, c);
        if self.register.linewise {
            let new_lines: Vec<String> =
                self.register.text.split('\n').map(str::to_owned).collect();
            let insert_at = if after { r + 1 } else { r };
            self.lines.splice(insert_at..insert_at, new_lines);
            self.dirty = true;
            self.refresh_search();
            (insert_at, 0)
        } else {
            let len = self.line_char_len(r);
            let insert_col = if after && len > 0 { c + 1 } else { c };
            let b = Self::byte_index(&self.lines[r], insert_col);
            let text = self.register.text.clone();
            if !text.contains('\n') {
                let added = text.chars().count();
                self.lines[r].insert_str(b, &text);
                self.dirty = true;
                self.refresh_search();
                (r, insert_col + added.saturating_sub(1))
            } else {
                let tail = self.lines[r].split_off(b);
                let mut parts: Vec<String> = text.split('\n').map(str::to_owned).collect();
                if let Some(first) = parts.first() {
                    self.lines[r].push_str(first);
                }
                if let Some(last) = parts.last_mut() {
                    last.push_str(&tail);
                }
                if parts.len() > 1 {
                    self.lines
                        .splice((r + 1)..(r + 1), parts.into_iter().skip(1));
                }
                self.dirty = true;
                self.refresh_search();
                (r, insert_col)
            }
        }
    }

    pub fn undo(&mut self, cur_row: usize, cur_col: usize) -> Option<(usize, usize)> {
        let snap = self.undo.pop()?;
        self.redo.push(UndoSnap {
            lines: self.lines.clone(),
            row: cur_row,
            col: cur_col,
        });
        self.lines = snap.lines;
        self.dirty = true;
        self.refresh_search();
        Some(self.clamp_pos(snap.row, snap.col, false))
    }

    pub fn redo(&mut self, cur_row: usize, cur_col: usize) -> Option<(usize, usize)> {
        let snap = self.redo.pop()?;
        self.undo.push(UndoSnap {
            lines: self.lines.clone(),
            row: cur_row,
            col: cur_col,
        });
        self.lines = snap.lines;
        self.dirty = true;
        self.refresh_search();
        Some(self.clamp_pos(snap.row, snap.col, false))
    }

    pub fn set_search(&mut self, query: &str) {
        self.search_query = query.to_string();
        self.refresh_search();
    }

    pub fn refresh_search(&mut self) {
        self.search_hits.clear();
        if self.search_query.is_empty() {
            return;
        }
        let q = &self.search_query;
        let q_chars = q.chars().count();
        for (row, line) in self.lines.iter().enumerate() {
            let mut offset = 0usize;
            while let Some(pos) = line[offset..].find(q) {
                let byte_start = offset + pos;
                let char_start = line[..byte_start].chars().count();
                self.search_hits.push(SearchHit {
                    row,
                    start: char_start,
                    end: char_start + q_chars,
                });
                offset = byte_start + q.len().max(1);
                if offset >= line.len() {
                    break;
                }
            }
        }
    }

    pub fn next_search_hit(
        &self,
        row: usize,
        col: usize,
        forward: bool,
    ) -> Option<(usize, usize, usize, usize)> {
        if self.search_hits.is_empty() {
            return None;
        }
        let total = self.search_hits.len();
        if forward {
            for (idx, h) in self.search_hits.iter().enumerate() {
                if h.row > row || (h.row == row && h.start > col) {
                    return Some((h.row, h.start, idx + 1, total));
                }
            }
            let h = &self.search_hits[0];
            Some((h.row, h.start, 1, total))
        } else {
            for (idx, h) in self.search_hits.iter().enumerate().rev() {
                if h.row < row || (h.row == row && h.start < col) {
                    return Some((h.row, h.start, idx + 1, total));
                }
            }
            let h = &self.search_hits[total - 1];
            Some((h.row, h.start, total, total))
        }
    }
}
