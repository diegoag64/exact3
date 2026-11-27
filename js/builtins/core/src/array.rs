pub fn clamp_index(index: f64, length: usize) -> usize {
    if index < 0. {
        (length as f64 + index).max(0.) as usize
    } else {
        (index as usize).min(length)
    }
}

pub enum ArrayCopy {
    Reverse,
    Replace(usize),
    Splice { start: usize, delete: usize },
}

pub enum CopySource {
    Property(usize),
    NewItem(usize),
}

impl ArrayCopy {
    pub fn length(&self, length: usize, inserted: usize) -> Option<usize> {
        match *self {
            Self::Splice { delete, .. } => (length - delete).checked_add(inserted),
            Self::Reverse | Self::Replace(_) => Some(length),
        }
    }

    pub fn source(&self, index: usize, length: usize, inserted: usize) -> CopySource {
        match *self {
            Self::Reverse => CopySource::Property(length - 1 - index),
            Self::Replace(item) if index == item => CopySource::NewItem(0),
            Self::Splice { start, .. } if (start..start + inserted).contains(&index) => {
                CopySource::NewItem(index - start)
            }
            Self::Splice { start, delete } if index >= start => {
                CopySource::Property(index - inserted + delete)
            }
            _ => CopySource::Property(index),
        }
    }
}
