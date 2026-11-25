use exact_game_core::{
    data, Identity, Insets, Player, Pointer, PointerPhase, Rect, Settings, Size, View, ViewId,
};
use exact_game_data::{shared_sort_by, Data};
use exact_game_input::Bindings;
use exact_game_replay::Capsule;
/// A named box outside the world that one view exposes to game presentation.
#[derive(Clone, Debug, PartialEq, exact_game_core::Data)]
pub struct Anchor {
    #[data(owned)]
    pub name: String,
    pub rect: [f32; 4],
}
/// One view supplied by a scenario start.
#[derive(Clone, Debug, PartialEq, exact_game_core::Data)]
pub struct ViewStart {
    pub id: u32,
    pub size: [f32; 2],
    pub scale: f32,
    pub safe_area: [f32; 4],
    #[data(owned)]
    pub anchors: Vec<Anchor>,
}
impl ViewStart {
    pub fn new(id: u32, width: f32, height: f32, scale: f32) -> Self {
        Self {
            id,
            size: [width, height],
            scale,
            safe_area: [0.0; 4],
            anchors: Vec::new(),
        }
    }
    pub fn safe_area(mut self, top: f32, right: f32, bottom: f32, left: f32) -> Self {
        self.safe_area = [top, right, bottom, left];
        self
    }
    pub fn anchor(mut self, name: &str, rect: [f32; 4]) -> Self {
        self.anchors.push(Anchor {
            name: name.to_owned(),
            rect,
        });
        self
    }
    pub(crate) fn make(&self) -> View {
        let mut view = View::new(
            ViewId(self.id),
            Size {
                width: self.size[0],
                height: self.size[1],
            },
            self.scale,
        )
        .with_safe_area(Insets {
            top: self.safe_area[0],
            right: self.safe_area[1],
            bottom: self.safe_area[2],
            left: self.safe_area[3],
        });
        for anchor in &self.anchors {
            view = view.with_anchor(
                &anchor.name,
                Rect {
                    x: anchor.rect[0],
                    y: anchor.rect[1],
                    width: anchor.rect[2],
                    height: anchor.rect[3],
                },
            );
        }
        view
    }
    pub(crate) fn pointer(&self, phase: PointerPhase, point: [f32; 2]) -> Pointer {
        let unit = |value| exact_game_core::math::round(value * 64.0) as i32;
        Pointer {
            position: [unit(point[0]), unit(point[1])],
            view_size: [unit(self.size[0]) as u32, unit(self.size[1]) as u32],
            view: self.id,
            phase,
            ray: None,
        }
    }
}
/// The person's presentation settings, encoded with the rest of a start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, exact_game_core::Data)]
pub struct PersonSettings {
    pub reduced_motion: bool,
    pub increased_contrast: bool,
    pub dark: bool,
}
impl From<PersonSettings> for Settings {
    fn from(value: PersonSettings) -> Self {
        Self {
            reduced_motion: value.reduced_motion,
            increased_contrast: value.increased_contrast,
            dark: value.dark,
            #[cfg(debug_assertions)]
            prove_present: true,
            #[cfg(debug_assertions)]
            prove_scratch: false,
        }
    }
}
/// One player and the action names their bindings provide.
#[derive(Clone, Debug, PartialEq, Eq, exact_game_core::Data)]
pub struct PlayerStart {
    pub player: Player,
    #[data(owned)]
    pub actions: Vec<String>,
}
impl PlayerStart {
    pub fn new(player: Player, actions: &[&str]) -> Self {
        let mut actions: Vec<String> = actions.iter().map(|name| (*name).to_owned()).collect();
        shared_sort_by(&mut actions, Ord::cmp);
        actions.dedup();
        Self { player, actions }
    }
    /// Takes the action names for `player` from a validated bindings table.
    pub fn from_bindings(player: Player, bindings: &Bindings) -> Self {
        let prefix = format!("p{} action ", player.0);
        let mut actions = bindings
            .to_text()
            .lines()
            .filter_map(|line| line.strip_prefix(&prefix))
            .filter_map(|line| line.split_whitespace().next())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        shared_sort_by(&mut actions, Ord::cmp);
        actions.dedup();
        Self { player, actions }
    }
    pub(crate) fn has(&self, action: &str) -> bool {
        self.actions.iter().any(|known| known == action)
    }
    fn normalize(&mut self) {
        shared_sort_by(&mut self.actions, Ord::cmp);
        self.actions.dedup();
    }
}
/// Where a scenario obtains its first world.
#[derive(Clone, Debug, PartialEq, exact_game_core::Data)]
pub enum Origin {
    #[data(tag = 0)]
    New {
        #[data(tag = 0, owned)]
        arguments: Vec<u8>,
        #[data(tag = 1)]
        seed: u64,
        #[data(tag = 2)]
        identity: Identity,
    },
    #[data(tag = 1)]
    Save(#[data(tag = 0, owned)] Vec<u8>),
    #[data(tag = 2)]
    Capsule {
        #[data(tag = 0, owned)]
        bytes: Vec<u8>,
        #[data(tag = 1)]
        tick: u64,
        #[data(tag = 2)]
        identity: Identity,
    },
    #[data(tag = 3)]
    SaveWith {
        #[data(tag = 0, owned)]
        bytes: Vec<u8>,
        #[data(tag = 1, owned)]
        content: Vec<Vec<u8>>,
    },
}
/// Frozen data from which a world scenario starts.
#[derive(Clone, Debug, PartialEq, exact_game_core::Data)]
pub struct Start {
    pub origin: Origin,
    #[data(owned)]
    pub views: Vec<ViewStart>,
    pub settings: PersonSettings,
    #[data(owned)]
    pub players: Vec<PlayerStart>,
}
impl Start {
    pub fn new<A: Data>(arguments: &A, seed: u64, identity: Identity) -> Self {
        Self::from_origin(Origin::New {
            arguments: data::encode(arguments),
            seed,
            identity,
        })
    }
    pub fn save(bytes: Vec<u8>) -> Self {
        Self::from_origin(Origin::Save(bytes))
    }
    /// A saved world with the source for its current and queued content digests.
    pub fn save_with(bytes: Vec<u8>, source: &exact_game_core::Content) -> Self {
        let mut content = Vec::new();
        source.each(|_, bytes| content.push(bytes.to_vec()));
        Self::from_origin(Origin::SaveWith { bytes, content })
    }
    pub fn capsule(capsule: &Capsule, tick: u64, identity: Identity) -> Self {
        Self::from_origin(Origin::Capsule {
            bytes: capsule.encode(),
            tick,
            identity,
        })
    }
    fn from_origin(origin: Origin) -> Self {
        Self {
            origin,
            views: Vec::new(),
            settings: PersonSettings::default(),
            players: Vec::new(),
        }
    }
    pub fn view(mut self, view: ViewStart) -> Self {
        self.views.push(view);
        self
    }
    pub fn player(mut self, mut player: PlayerStart) -> Self {
        player.normalize();
        self.players.push(player);
        self
    }
    pub fn settings(mut self, settings: PersonSettings) -> Self {
        self.settings = settings;
        self
    }
    pub(crate) fn normalize(&mut self) {
        for player in &mut self.players {
            player.normalize();
        }
    }
}
