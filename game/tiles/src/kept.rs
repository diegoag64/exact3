//! Tiles whose atlas is a picture from a file (LLP 1183.006 B4, B9). A game that
//! names no picture links none of it.

use crate::picture::{sync_layers, TileLook, Tiles};
use crate::{ReportIndex, TileLayer};
use exact_game_2d::{Sprite, Sprites};
use exact_game_asset::{Picture, Shelf, Texture};
use exact_game_core::data::OrderedMap;
use exact_game_core::math::Vec2;
use exact_game_render_core::{
    Changes, Pass, Producer, Records, Registrar, Reported, Role, ViewMath,
};
use std::marker::PhantomData;

impl Tiles {
    /// Tiles whose atlas is `texture`, a picture from a file baked with `tiles`
    /// beside it: the size of its file, cut by its grid, written as it arrives
    /// with the pictures of `start`, in an array of this producer's own. A tile
    /// names a cell of its grid as it names one of a computed atlas; a tile
    /// past the picture's cells (a save made before the picture was baked
    /// again smaller) draws the placeholder.
    ///
    /// It draws [`TileLayer`] looks; a second atlas draws a look of its own
    /// ([`PictureTiles::drawing`]), as one producer draws a look.
    ///
    /// # Panics
    /// When the catalogue `shelf` holds has no such picture baked `tiles`.
    pub fn of(shelf: &Shelf, texture: Texture) -> PictureTiles {
        Self::of_with::<true>(shelf, texture)
    }

    /// Selects waiting at build time. With `WAIT = false`, the picture must
    /// precede its first tile look; an earlier look refuses and names this fix.
    pub fn of_with<const WAIT: bool>(shelf: &Shelf, texture: Texture) -> PictureTiles {
        // Built apart from `new`, so a game that calls only `new` keeps its
        // one caller of each part, and links what it did.
        let tiles = Tiles {
            sprites: Sprites::kept_with::<WAIT>(shelf, texture),
            reports: ReportIndex(std::rc::Rc::new(std::cell::RefCell::new(OrderedMap::new()))),
            layers: OrderedMap::new(),
            #[cfg(debug_assertions)]
            work: Default::default(),
            #[cfg(debug_assertions)]
            rebuild_all: false,
            #[cfg(debug_assertions)]
            forget_removed: false,
            #[cfg(debug_assertions)]
            unscoped: false,
            #[cfg(debug_assertions)]
            retain_slots: false,
            #[cfg(debug_assertions)]
            ignore_alpha: false,
            #[cfg(debug_assertions)]
            ignore_blend: false,
        };
        PictureTiles {
            tiles,
            picture: Picture(texture.0),
            #[cfg(debug_assertions)]
            cells_unchecked: false,
            look: PhantomData,
        }
    }
}

/// The producer [`Tiles::of`] makes: tiles whose atlas is written as its
/// picture arrives, drawing the looks `L`.
pub struct PictureTiles<L: TileLook = TileLayer> {
    tiles: Tiles,
    picture: Picture,
    #[cfg(debug_assertions)]
    cells_unchecked: bool,
    look: PhantomData<L>,
}

impl<L: TileLook> PictureTiles<L> {
    /// The same tiles drawing the looks `M`, a game's own look that holds a
    /// [`TileLayer`]: what a second atlas draws, since one producer draws a look.
    pub fn drawing<M: TileLook>(self) -> PictureTiles<M> {
        PictureTiles {
            tiles: self.tiles,
            picture: self.picture,
            #[cfg(debug_assertions)]
            cells_unchecked: self.cells_unchecked,
            look: PhantomData,
        }
    }

    /// Seeds a retained-record traversal into picture resolution.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn seed_picture_scan(&self) {
        self.tiles.sprites.seed_picture_scan();
    }

    /// Counts pending tile payload visits, independently of chunk rebuilds.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn picture_work(&self) -> std::rc::Rc<std::cell::Cell<u64>> {
        self.tiles.sprites.picture_work()
    }

    /// The tiles, for their counters and seeds.
    pub fn tiles(&mut self) -> &mut Tiles {
        &mut self.tiles
    }

    /// Draws a tile as a cell of the atlas, unchecked against the picture's.
    #[doc(hidden)]
    #[cfg(debug_assertions)]
    pub fn seed_cells_unchecked(&mut self) {
        self.cells_unchecked = true;
    }
}

impl<L: TileLook> Producer for PictureTiles<L> {
    fn register(&mut self, out: &mut Registrar<'_>) {
        self.tiles.register_look::<L>(out);
    }
    /// A tile shows a frame of the picture: past its cells, the placeholder.
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        let size = Vec2::splat(1.0);
        #[cfg(debug_assertions)]
        if self.cells_unchecked {
            sync_layers!(self.tiles, changes, out, L, tile => Sprite::cell(tile, size), L::tiles);
            return;
        }
        let picture = self.picture;
        let frame = |tile: u16| Sprite::of(picture).frame(u32::from(tile)).size(size);
        sync_layers!(self.tiles, changes, out, L, tile => frame(tile), L::tiles);
        self.tiles.sprites.sync_pictures(out);
    }
    fn forget_view(&mut self, view: exact_game_core::ViewId) {
        self.tiles.sprites.forget_view(view);
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.tiles.draw(role, pass);
    }
    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        self.tiles.report(view, out);
    }
    fn layer(&mut self, binding: u32, layer: u32) -> &mut [u8] {
        self.tiles.sprites.layer(binding, layer)
    }
}
