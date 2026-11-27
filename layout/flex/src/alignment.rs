use exact_layout::*;

#[derive(Clone, Copy)]
pub(crate) enum Packing {
    Start,
    End,
    Center,
    Between,
    Around(bool),
    Evenly(bool),
}

impl Packing {
    pub fn justify(j: JustifyContent, reverse: bool) -> Self {
        match j {
            JustifyContent::FlexEnd => Self::End,
            JustifyContent::Start if reverse => Self::End,
            JustifyContent::End if !reverse => Self::End,
            JustifyContent::Center => Self::Center,
            JustifyContent::SpaceBetween => Self::Between,
            JustifyContent::SpaceAround => Self::Around(reverse),
            JustifyContent::SpaceEvenly => Self::Evenly(reverse),
            _ => Self::Start,
        }
    }
    pub fn lines(a: AlignContent, reverse: bool) -> Self {
        match a {
            AlignContent::FlexEnd => Self::End,
            AlignContent::Start if reverse => Self::End,
            AlignContent::End if !reverse => Self::End,
            AlignContent::Center => Self::Center,
            AlignContent::SpaceBetween => Self::Between,
            AlignContent::SpaceAround => Self::Around(reverse),
            AlignContent::SpaceEvenly => Self::Evenly(reverse),
            _ => Self::Start,
        }
    }
    pub fn before(self, index: usize, count: usize, free: i64) -> i64 {
        let i = index as i128;
        let n = count as i128;
        let f = i128::from(free);
        match self {
            Self::Start => 0,
            Self::End => free,
            Self::Center => free / 2,
            Self::Between if free > 0 && n > 1 => (f * i / (n - 1)) as i64,
            Self::Around(_) if free > 0 => (f * (2 * i + 1) / (2 * n)) as i64,
            Self::Evenly(_) if free > 0 => (f * (i + 1) / (n + 1)) as i64,
            Self::Around(true) | Self::Evenly(true) => free,
            _ => 0,
        }
    }
    /// The sole item in the static-position rectangle (CSS Flexbox 1 §4.1).
    pub fn static_alignment(self, reverse: bool) -> StaticAlignment {
        use StaticAlignment::*;
        match (self, reverse) {
            (Self::End, false) | (Self::Start | Self::Between, true) => Far,
            (Self::End, true) | (Self::Start | Self::Between, false) => Near,
            (Self::Center, _) => Center,
            (Self::Around(fallback_end) | Self::Evenly(fallback_end), reverse) => {
                if fallback_end ^ reverse {
                    SafeCenterFar
                } else {
                    SafeCenterNear
                }
            }
        }
    }
}
pub(crate) fn cross_packing(a: AlignItems, reverse: bool) -> Packing {
    match a {
        AlignItems::FlexEnd => Packing::End,
        AlignItems::Start if reverse => Packing::End,
        AlignItems::End if !reverse => Packing::End,
        AlignItems::Center => Packing::Center,
        _ => Packing::Start,
    }
}
pub(crate) fn cross_offset(a: AlignItems, reverse: bool, free: i64) -> i64 {
    cross_packing(a, reverse).before(0, 1, free)
}
