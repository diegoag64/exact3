# Unicode case folding

`CaseFolding.txt` is the Unicode 18.0.0 Case Folding Properties file used for
simple case folding in Unicode regular expressions. Its SHA-256 is
`a004797658a457bec4dc11683e39f69249ea3b595b752dbea6721c4c9f587b0d`.

[Unicode Character Database release data](https://github.com/unicode-org/unicodetools/blob/main/unicodetools/data/ucd/18.0.0/CaseFolding.txt)

`IdentifierProperties.txt` keeps the `ID_Start` and `ID_Continue` rows of
`DerivedCoreProperties.txt` for named captures. Its source matches the
Unicode 18.0.0 digest in `text/engine/tests/ucd.sha256`.

`properties.txt` contains the interval sets and aliases for Unicode property
escapes, as hexadecimal text of 64 bytes a line that the build decodes into the
linked table. Regenerate it with
`python3 generate_properties.py <UCD directory> properties.txt` from this
directory. The generator checks `property-inputs.sha256` before reading the
inputs and records the SHA-256 of what it wrote in `properties.sha256`; a
test of this crate refuses a `properties.txt` with another digest, so the
table changes only by regenerating it. Only the property tier references this
table.

[Unicode 18.0.0 release data](https://github.com/unicode-org/unicodetools/tree/main/unicodetools/data/ucd/18.0.0)
