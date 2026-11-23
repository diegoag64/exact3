//! The contact list every tier returns.

use exact_game_core::Entity;

/// Whether a pair began touching or stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Phase {
    Began,
    Ended,
}

/// A pair of entities, the lower first, that began or stopped touching.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Contact {
    pub low: Entity,
    pub high: Entity,
    pub phase: Phase,
}

impl Contact {
    /// The pair in its order.
    ///
    /// # Panics
    /// On an entity paired with itself.
    pub fn new(a: Entity, b: Entity, phase: Phase) -> Contact {
        assert_ne!(
            a, b,
            "{a} cannot touch itself; a contact pairs two entities"
        );
        let (low, high) = if a < b { (a, b) } else { (b, a) };
        Contact { low, high, phase }
    }
}

/// The pairs that began or stopped touching since a tier last reported, in order
/// of the lower entity, then the higher; a pair that goes on touching is not in
/// it. A pair may be in it more than once, as a body that crosses a sensor
/// within a step is: its entries are in the order they happened, and alternate,
/// `Began` then `Ended` or `Ended` then `Began`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contacts(Vec<Contact>);

impl Contacts {
    /// The list of these contacts, in its order: sorted by pair, and within a
    /// pair kept in the order given.
    ///
    /// # Panics
    /// Naming the pair, when it is given the same way twice in a row.
    pub fn new(list: Vec<Contact>) -> Contacts {
        Contacts::sorted(list, false)
    }

    /// [`Contacts::new`] with its sort broken on purpose (LLP 1177.010 W1):
    /// within a pair, `Began` first.
    #[doc(hidden)]
    pub fn new_seeded(list: Vec<Contact>, by_phase: bool) -> Contacts {
        Contacts::sorted(list, by_phase)
    }

    fn sorted(mut list: Vec<Contact>, by_phase: bool) -> Contacts {
        match by_phase {
            true => list.sort_unstable(),
            false => list.sort_by_key(|c| (c.low, c.high)),
        }
        for pair in list.windows(2) {
            let same = (pair[0].low, pair[0].high) == (pair[1].low, pair[1].high);
            assert!(
                !same || pair[0].phase != pair[1].phase,
                "{} and {} are in a contact list as {:?} twice in a row; a pair's entries \
                 alternate in the order they happened, `Began` then `Ended` or `Ended` then \
                 `Began`",
                pair[0].low,
                pair[0].high,
                pair[0].phase
            );
        }
        Contacts(list)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Contact> {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a Contacts {
    type Item = &'a Contact;
    type IntoIter = std::slice::Iter<'a, Contact>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
