use super::{DataSource, Runner};
use crate::store::{Store, StoreWrite};

impl<D: DataSource> Runner<D> {
    /// The store's writes since the last take, in order, for the host to
    /// persist (LLP 1018 D1) — only from commits that applied.
    pub fn take_store_writes(&mut self) -> Vec<StoreWrite> {
        let writes = self.store.take_writes();
        self.presence_writes(writes)
    }

    /// The names the store holds a value for — never the values (LLP 1018
    /// D5: a token is not the agent's to see).
    /// A presence name is listed with its occupancy, `token: locked,
    /// user-presence`, `pending`, `plain` or `absent` (LLP 1133.010 §7).
    pub fn store_names(&self) -> Vec<String> {
        let presence = self.presence_list();
        let mut names: Vec<String> = (self.store.names().into_iter())
            .filter(|n| !n.starts_with(Store::PRESENCE) && !presence.iter().any(|(p, _)| p == n))
            .map(str::to_string)
            .collect();
        names.extend(
            presence
                .into_iter()
                .map(|(name, said)| format!("{name}: {said}")),
        );
        names.sort();
        names
    }

    /// The store, for a test that reads what an action kept.
    pub fn store(&self) -> &Store {
        &self.store
    }
}
