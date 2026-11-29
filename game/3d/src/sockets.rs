//! Frame-only attachments to named nodes (LLP 1183.007 L5).
use exact_game_core::{components, math::Pose, Entity, ViewId};

/// Places an instance at a named node of a model owner, followed by `offset`.
/// Hosts belong to the world by default. A view host must share the socket's view.
/// Missing hosts or names draw nothing; chains and cycles are refused.
#[derive(Clone, Debug, PartialEq)]
pub struct AtJoint {
    pub host: Entity,
    pub name: String,
    pub scope: Option<ViewId>,
    pub offset: Pose,
}
impl AtJoint {
    pub fn new(host: Entity, name: impl Into<String>) -> Self {
        Self {
            host,
            name: name.into(),
            scope: None,
            offset: Pose::IDENTITY,
        }
    }
    pub fn offset(mut self, offset: Pose) -> Self {
        self.offset = offset;
        self
    }
    pub fn in_view(mut self, view: ViewId) -> Self {
        self.scope = Some(view);
        self
    }
}
components! { looks: [AtJoint] }

impl crate::Solids {
    /// Enables named attachments beside animation; capacity bounds both kinds of model owner.
    /// Refuses enabled lamps; call this first, then `socket_lamps()` for carried lights.
    #[inline(always)]
    pub fn socket_models<A: Into<crate::ModelAssets>>(
        self,
        assets: A,
        instances: u32,
        rows: u32,
    ) -> Result<(crate::Solids<crate::Animated>, crate::AnimationState), &'static str> {
        crate::animate::socket_models(self, assets, instances, rows)
    }
}
