//! Serde's enum declaration metadata includes every variant rustc enabled.
use serde::de::{self, Deserialize, Deserializer, Visitor};
use std::collections::BTreeSet;

pub fn names<T: for<'de> Deserialize<'de>>(prefix: &str) -> BTreeSet<String> {
    struct Census<'a>(&'a mut BTreeSet<String>, &'a str);
    impl<'de> Deserializer<'de> for Census<'_> {
        type Error = de::value::Error;
        fn deserialize_enum<V: Visitor<'de>>(
            self,
            _: &'static str,
            variants: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Self::Error> {
            self.0
                .extend(variants.iter().map(|v| format!("{}::{v}", self.1)));
            Err(de::Error::custom(
                "enum census stops before reading a payload",
            ))
        }
        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
            Err(de::Error::custom("receiver must be an enum"))
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf
            option unit unit_struct newtype_struct seq tuple tuple_struct map struct
            identifier ignored_any
        }
    }
    let mut found = BTreeSet::new();
    assert!(T::deserialize(Census(&mut found, prefix)).is_err());
    assert!(
        !found.is_empty(),
        "{prefix}: receiver has no enum declaration metadata"
    );
    found
}
