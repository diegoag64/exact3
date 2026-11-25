//! The durable store's refusal block, read by the page build's cross-crate check.

macro_rules! table {
    ($($name:ident($($arg:ident: $ty:ty),*) = $code:literal: $text:literal;)*) => {
        pub const TABLE: [(&str, &str); 4] = [$(($code, $text)),*];
    };
}

table! {
    name() = "E0740": "blob name is not allowed; fix: use 1 to 64 ASCII letters, digits, `-`, `_` or `.`, without a leading `.`";
    unavailable() = "E0741": "storage is unavailable; fix: enable storage or choose another store";
    quota(size: usize) = "E0742": "storage quota refused a {size}-byte blob; fix: free storage or write a smaller blob";
    fault() = "E0743": "stored data or a storage operation failed; fix: reset bad data or reopen the store";
}
