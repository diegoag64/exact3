pub fn clamp_index(index: f64, length: usize) -> usize {
    if index < 0. {
        (length as f64 + index).max(0.) as usize
    } else {
        (index as usize).min(length)
    }
}

/// The same clamp over an array-like length, a safe integer on every target.
pub fn clamp_length_index(index: f64, length: u64) -> u64 {
    if index < 0. {
        (length as f64 + index).max(0.) as u64
    } else {
        index.min(length as f64) as u64
    }
}

pub enum ArrayCopy {
    Reverse,
    Replace(u64),
    Splice { start: u64, delete: u64 },
}

pub enum CopySource {
    Property(u64),
    NewItem(usize),
}

impl ArrayCopy {
    pub fn length(&self, length: u64, inserted: u64) -> Option<u64> {
        match *self {
            Self::Splice { delete, .. } => (length - delete).checked_add(inserted),
            Self::Reverse | Self::Replace(_) => Some(length),
        }
    }

    pub fn source(&self, index: u64, length: u64, inserted: u64) -> CopySource {
        match *self {
            Self::Reverse => CopySource::Property(length - 1 - index),
            Self::Replace(item) if index == item => CopySource::NewItem(0),
            Self::Splice { start, .. } if (start..start + inserted).contains(&index) => {
                CopySource::NewItem((index - start) as usize)
            }
            Self::Splice { start, delete } if index >= start => {
                CopySource::Property(index - inserted + delete)
            }
            _ => CopySource::Property(index),
        }
    }
}
