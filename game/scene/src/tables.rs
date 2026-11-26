//! Tables read by key (LLP 1183.004 K8, K21): typed rows of a listed record,
//! one table a row type. A read finds its key by a binary search and decodes
//! the one row, which was validated when the bundle was resolved. A table's key
//! texts are not in the bundle: `each` passes each key's id, and a development
//! build names the nearest key from the texts the bake writes beside it.

use crate::refusal as no;
use crate::Scenes;
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
use exact_game_core::data::Hasher;
use exact_game_core::data::{self, fnv1a, Named};
use exact_game_core::Data;

#[derive(Clone, Data)]
struct KeyTexts {
    digest: u64,
    #[data(owned)]
    texts: Vec<String>,
}

/// A table's row type: a record the game lists for tools (K8).
pub trait TableRow: Data + Named {}
impl<T: Data + Named> TableRow for T {}

/// A row's key, as its id: `fnv1a` of its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct KeyId(pub u64);

/// The tables of a world's [`Scenes`].
#[derive(Clone, Copy)]
pub struct Tables<'a> {
    scenes: &'a Scenes,
}

impl Scenes {
    /// The bundle's tables, read by row type and key.
    pub fn tables(&self) -> Tables<'_> {
        Tables { scenes: self }
    }

    /// Gives the key texts the bake wrote beside the bundle ([`key_texts`]), for
    /// a development build's refusals to name the nearest key. Once a bundle;
    /// false for bytes that are not key texts, or a second time.
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub fn name_keys(&self, texts: &[u8]) -> bool {
        self.name_keys_checked(texts, true)
    }

    /// [`name_keys`](Self::name_keys) without comparing the bundle identity: a
    /// reader broken on purpose for the publication check's seeded refusal.
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn name_keys_unchecked(&self, texts: &[u8]) -> bool {
        self.name_keys_checked(texts, false)
    }

    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    fn name_keys_checked(&self, texts: &[u8], checked: bool) -> bool {
        let Ok(KeyTexts { digest, texts }) = data::decode::<KeyTexts>(texts) else {
            return false;
        };
        let ours = *self.resolved.text_bundle.get_or_init(|| {
            let mut hash = Hasher::new();
            hash.bytes(&data::encode(self.bundle()));
            hash.finish()
        });
        if checked && digest != ours {
            #[cfg(debug_assertions)]
            if self.resolved.text_mismatch.set(()).is_ok() {
                eprintln!(
                    "scene key texts name another bundle; key names are unavailable; fix: bake the scene again"
                );
            }
            return false;
        }
        self.resolved.texts.set(texts).is_ok()
    }
}

/// The key texts beside a bundle: every table's keys and every scene's key
/// paths, which a bundle holds only as ids. Not in the bundle's digest, and
/// read by no delivery build.
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
pub fn key_texts<'a>(digest: u64, texts: impl IntoIterator<Item = &'a str>) -> Vec<u8> {
    let texts: Vec<String> = texts.into_iter().map(str::to_owned).collect();
    data::encode(&KeyTexts { digest, texts })
}

impl Tables<'_> {
    /// The row of `key` in the table of `R`, if there is one.
    pub fn get<R: TableRow>(&self, key: &str) -> Option<R> {
        let found = self
            .scenes
            .row(fnv1a(R::NAME.as_bytes()), fnv1a(key.as_bytes()));
        found.map(|bytes| self.decode(bytes))
    }

    /// The row of `key` in the table of `R`.
    ///
    /// # Panics
    /// When the table has no such row, naming the table and the key, and in a
    /// development build that was given the key texts, the nearest key.
    #[track_caller]
    pub fn require<R: TableRow>(&self, key: &str) -> R {
        match self.get(key) {
            Some(row) => row,
            None => self.missing(R::NAME, key),
        }
    }

    /// Each row of the table of `R` with its key's id, in authored order.
    pub fn each<R: TableRow>(&self, mut f: impl FnMut(KeyId, R)) {
        let Some(t) = self.scenes.table(fnv1a(R::NAME.as_bytes())) else {
            return;
        };
        let table = &self.scenes.bundle().tables[t];
        for &i in &table.order {
            let row = self.decode(self.scenes.row_at(t, i as usize));
            f(KeyId(table.keys[i as usize]), row);
        }
    }

    fn decode<R: Data>(&self, bytes: &[u8]) -> R {
        self.scenes.count(|w| w.decoded += 1);
        data::decode(bytes).expect("a table row is validated when its bundle is resolved")
    }

    #[cold]
    #[track_caller]
    fn missing(&self, row: &'static str, key: &str) -> ! {
        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
        {
            let nearest = self.nearest(fnv1a(row.as_bytes()), key);
            let nearest = nearest.map_or(String::new(), |n| format!("; nearest `{n}`"));
            panic!("{}", no::missing(row, key.to_owned(), nearest));
        }
        #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
        {
            let refused = no::missing(row, key.to_owned(), String::new());
            exact_game_core::data::refusal::raise_refusal(refused.data)
        }
    }

    /// Of the table's key texts, the one at the least edit distance from `key`,
    /// at most two, ties broken by text order (LLP 1183.001 A11).
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    fn nearest(&self, row: u64, key: &str) -> Option<&str> {
        let (t, texts) = (self.scenes.table(row)?, self.scenes.resolved.texts.get()?);
        let keys = &self.scenes.bundle().tables[t].keys;
        let ours = texts
            .iter()
            .filter(|k| keys.binary_search(&fnv1a(k.as_bytes())).is_ok());
        let near = ours.map(|k| (distance(k.as_bytes(), key.as_bytes()), k.as_str()));
        near.filter(|(d, _)| *d <= 2).min().map(|(_, k)| k)
    }
}

/// The edit distance between two byte strings: insertions, deletions and
/// substitutions.
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
fn distance(a: &[u8], b: &[u8]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let next = (diagonal + usize::from(x != y))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diagonal = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}
