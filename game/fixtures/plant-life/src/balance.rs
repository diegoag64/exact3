//! The balance: the seed catalogue, the mutations and what multiplies a fruit's
//! value, the odds a ripening fruit rolls, the weather's odds, the market's orders
//! and the farm's rules. It is code, so a balance is a build: the game's identity
//! carries its digest, and a save made under another balance names another identity.

/// Ticks a second. A garden needs no faster step: walking is the only motion, and
/// every tick of a long catch-up is paid for.
pub const HZ: u32 = 30;

/// Garden ticks in `seconds`.
pub const fn seconds(seconds: u64) -> u64 {
    seconds * HZ as u64
}

/// How rare a seed is in the shop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rarity {
    Common,
    Uncommon,
    Rare,
    Legendary,
    Mythical,
    Divine,
}

/// One kind of seed: its price, its growth and the fruit it bears.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    pub id: &'static str,
    pub name: &'static str,
    pub rarity: Rarity,
    pub price: u64,
    /// Seconds from planting to the first fruit.
    pub grow_s: u32,
    /// Seconds a fruit takes to ripen, and to regrow after a harvest; zero for a
    /// single-harvest crop, whose one fruit is ripe as it appears.
    pub fruit_s: u32,
    /// Fruit slots on a mature plant; a single-harvest crop has one.
    pub slots: u8,
    /// Coins for a plain fruit at its base weight.
    pub value: u64,
    /// The base weight, in kilograms.
    pub weight: f32,
    /// The chance in a thousand that a restock offers the seed, and its most stock.
    pub appear: u32,
    pub max_stock: u32,
    /// The mature plant's height in metres: where its fruit hangs.
    pub height: f32,
}

impl Crop {
    /// Whether a harvest leaves the plant to bear again.
    pub const fn regrows(&self) -> bool {
        self.fruit_s > 0
    }
}

macro_rules! crops {
    ($($id:literal $name:literal $rarity:ident $price:literal $grow:literal $fruit:literal
       $slots:literal $value:literal $weight:literal $appear:literal $stock:literal
       $height:literal;)*) => {
        /// Every seed, cheapest first. A crop's index is its saved kind.
        pub const CROPS: [Crop; [$($id),*].len()] = [$(Crop {
            id: $id,
            name: $name,
            rarity: Rarity::$rarity,
            price: $price,
            grow_s: $grow,
            fruit_s: $fruit,
            slots: $slots,
            value: $value,
            weight: $weight,
            appear: $appear,
            max_stock: $stock,
            height: $height,
        }),*];
    };
}

// id, name, rarity, price, grow s, fruit s, slots, value, kg, appear ‰, stock, height
crops! {
    "carrot" "Carrot" Common 10 20 0 1 18 0.25 1000 25 0.4;
    "strawberry" "Strawberry" Common 50 40 30 4 14 0.25 900 12 0.5;
    "blueberry" "Blueberry" Uncommon 400 60 40 5 40 0.18 700 8 0.6;
    "tomato" "Tomato" Rare 800 90 60 4 60 0.45 500 6 0.9;
    "corn" "Corn" Rare 1300 120 80 3 75 0.6 400 5 1.4;
    "watermelon" "Watermelon" Rare 2500 180 0 1 2700 7.0 300 4 0.5;
    "pumpkin" "Pumpkin" Legendary 3000 240 0 1 3400 6.0 250 3 0.5;
    "apple" "Apple" Legendary 3250 300 90 6 270 2.8 200 3 2.4;
    "bamboo" "Bamboo" Legendary 4000 200 0 1 4000 3.8 200 5 2.8;
    "coconut" "Coconut" Mythical 6000 420 120 3 400 14.0 120 2 3.2;
    "cactus" "Cactus" Mythical 15000 360 150 3 3400 7.0 100 2 1.8;
    "dragon" "Dragon Fruit" Mythical 50000 600 180 4 4750 11.0 60 2 1.6;
    "mango" "Mango" Mythical 100000 720 200 4 6300 14.0 40 1 2.6;
    "grape" "Grape" Divine 850000 900 240 6 7850 3.0 10 1 1.4;
}

/// The most fruit slots any crop has.
pub const MAX_SLOTS: usize = 6;
/// The number of crops.
pub const KINDS: usize = CROPS.len();

/// The crop of a saved kind.
pub fn crop(kind: u8) -> &'static Crop {
    &CROPS[kind as usize]
}

/// A fruit's mutations, as bits. Gold and Rainbow are growth variants (at most one);
/// the rest come from the weather and stack.
pub const GOLD: u8 = 1;
pub const RAINBOW: u8 = 2;
pub const WET: u8 = 4;
pub const CHILLED: u8 = 8;
pub const SHOCKED: u8 = 16;
pub const FROZEN: u8 = 32;

/// Each mutation's name and value multiplier, in bit order.
pub const MUTATIONS: [(&str, u64); 6] = [
    ("Gold", 20),
    ("Rainbow", 50),
    ("Wet", 2),
    ("Chilled", 2),
    ("Shocked", 100),
    ("Frozen", 10),
];

/// Odds, in parts a million of one draw.
pub const MILLION: u64 = 1_000_000;
/// A draw below this is Rainbow; below `GOLD_BELOW`, Gold.
pub const RAINBOW_BELOW: u64 = 1_000;
pub const GOLD_BELOW: u64 = 11_000;
pub const RAIN_WET: u64 = 500_000;
/// In snow a fruit is Chilled, or failing that Frozen.
pub const SNOW_CHILLED: u64 = 400_000;
pub const SNOW_FROZEN: u64 = 100_000;
pub const STORM_WET: u64 = 500_000;
pub const STORM_SHOCKED: u64 = 30_000;
/// A ripe fruit's weight is its base times a draw in [0.8, 1.4), in millionths.
pub const WEIGHT_LOW: u64 = 800_000;
pub const WEIGHT_SPAN: u64 = 600_000;
/// A giant's chance, and what a giant's and a fed fruit's weight is multiplied by.
pub const GIANT: u64 = 20_000;
pub const GIANT_WEIGHT: f32 = 3.0;
pub const FED_WEIGHT: f32 = 1.25;

/// A clear sky's change: a draw below this brings rain; below `SNOW_BELOW`, snow;
/// otherwise a storm.
pub const RAIN_BELOW: u64 = 600_000;
pub const SNOW_BELOW: u64 = 850_000;
/// How long weather lasts, in seconds, both ends inclusive.
pub const STORMY_S: [u64; 2] = [60, 120];
pub const CLEAR_S: [u64; 2] = [180, 420];

/// The market's requests, in order: crop kind, quantity, bonus coins.
pub const ORDERS: [(u8, u32, u64); 5] = [
    (0, 1, 30),
    (1, 4, 400),
    (2, 5, 600),
    (3, 4, 1300),
    (4, 3, 2400),
];

/// Tiles a side at the start, and at most.
pub const START_SIZE: u16 = 6;
pub const MAX_SIZE: u16 = 256;
pub const START_COINS: u64 = 20;
/// Doses the watering can and the plant-food pouch hold.
pub const WATER: u8 = 3;
pub const FOOD: u8 = 3;
/// Expanding a garden of side `n` costs this times `n³`, and adds two a side.
pub const EXPAND_COST: u64 = 25;
pub const EXPAND_BY: u16 = 2;
/// The shop restocks this often, in seconds.
pub const RESTOCK_S: u64 = 300;
/// A garden day and night, in seconds.
pub const DAY_S: u64 = 600;

/// A fruit's value: `base × (weight / base weight)² × variant × (1 + Σ(environment − 1))`,
/// rounded half away from zero, and at least one coin. The weight's ratio is an
/// `f32` division widened to `f64`; the product is `f64` multiplication in that
/// order, and the rounding is a truncation and a subtraction, each exact. Every
/// step is IEEE arithmetic, one result on every architecture.
pub fn value(kind: u8, weight: f32, muts: u8) -> u64 {
    let c = crop(kind);
    let variant = if muts & RAINBOW != 0 {
        MUTATIONS[1].1
    } else if muts & GOLD != 0 {
        MUTATIONS[0].1
    } else {
        1
    };
    let environment = (2..MUTATIONS.len())
        .filter(|&bit| muts & (1 << bit) != 0)
        .map(|bit| (MUTATIONS[bit].1 - 1) as f64)
        .sum::<f64>();
    let ratio = f64::from(weight / c.weight);
    let coins = c.value as f64 * ratio * ratio * variant as f64 * (1.0 + environment);
    rounded(coins).max(1)
}

/// A nonnegative amount to the nearest whole, halves up; past `u64::MAX`, that.
fn rounded(x: f64) -> u64 {
    let whole = x as u64;
    if x - whole as f64 >= 0.5 {
        whole.saturating_add(1)
    } else {
        whole
    }
}

/// The names of a fruit's mutations, in bit order.
pub fn mutation_names(muts: u8) -> impl Iterator<Item = &'static str> {
    (0..MUTATIONS.len())
        .filter(move |&bit| muts & (1 << bit) != 0)
        .map(|bit| MUTATIONS[bit].0)
}

/// The order at index `n`, if the market has one.
pub fn order(n: u32) -> Option<(u8, u32, u64)> {
    ORDERS.get(n as usize).copied()
}

/// What it costs to expand a garden of side `size`.
pub fn expand_cost(size: u16) -> u64 {
    u64::from(size).pow(3) * EXPAND_COST
}

const fn fold(hash: u64, word: u64) -> u64 {
    (hash ^ word).wrapping_mul(0x0000_0100_0000_01b3)
}

/// A digest of every number above: the content of the game's identity.
pub const fn digest() -> u64 {
    digest_of(&CROPS)
}

/// The digest of a balance with these crops and every other number above.
pub const fn digest_of(crops: &[Crop; KINDS]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < crops.len() {
        let c = &crops[i];
        let words = [
            c.price,
            c.grow_s as u64,
            c.fruit_s as u64,
            c.slots as u64,
            c.value,
            c.weight.to_bits() as u64,
            c.appear as u64,
            c.max_stock as u64,
            c.height.to_bits() as u64,
        ];
        let mut j = 0;
        while j < words.len() {
            hash = fold(hash, words[j]);
            j += 1;
        }
        i += 1;
    }
    let mut j = 0;
    while j < MUTATIONS.len() {
        hash = fold(hash, MUTATIONS[j].1);
        j += 1;
    }
    let mut j = 0;
    while j < ORDERS.len() {
        hash = fold(
            fold(fold(hash, ORDERS[j].0 as u64), ORDERS[j].1 as u64),
            ORDERS[j].2,
        );
        j += 1;
    }
    let odds = [
        RAINBOW_BELOW,
        GOLD_BELOW,
        RAIN_WET,
        SNOW_CHILLED,
        SNOW_FROZEN,
        STORM_WET,
        STORM_SHOCKED,
        WEIGHT_LOW,
        WEIGHT_SPAN,
        GIANT,
        GIANT_WEIGHT.to_bits() as u64,
        FED_WEIGHT.to_bits() as u64,
        RAIN_BELOW,
        SNOW_BELOW,
        STORMY_S[0],
        STORMY_S[1],
        CLEAR_S[0],
        CLEAR_S[1],
        START_SIZE as u64,
        MAX_SIZE as u64,
        START_COINS,
        WATER as u64,
        FOOD as u64,
        EXPAND_COST,
        EXPAND_BY as u64,
        RESTOCK_S,
        DAY_S,
    ];
    let mut j = 0;
    while j < odds.len() {
        hash = fold(hash, odds[j]);
        j += 1;
    }
    hash
}
