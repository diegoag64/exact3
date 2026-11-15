//! Citations of the design record in any text: `LLP <number>`, an optional
//! section (`§3`, `E4`, `step 15`), and further numbers joined by `, `,
//! ` and ` or ` or ` (`LLP 1172.000, 1172.001`). Comments, `@ref`
//! annotations, strings and prose are read alike: a citation is a citation
//! wherever it is written.

use crate::record::is_number;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cite {
    pub number: String,
    pub section: Option<String>,
    /// Byte offsets of the number in the text.
    pub start: usize,
    pub end: usize,
}

/// The length of the number at the start of `s`: four digits, then any
/// `.NNN`, not followed by another digit.
fn number_len(s: &[u8]) -> Option<usize> {
    let digit = |i: usize| s.get(i).is_some_and(u8::is_ascii_digit);
    if !(0..4).all(digit) {
        return None;
    }
    let mut n = 4;
    while s.get(n) == Some(&b'.') && (n + 1..n + 4).all(digit) && !digit(n + 4) {
        n += 4;
    }
    (!digit(n)).then_some(n)
}

/// The length of a section after a number, including its leading space.
fn section_len(s: &[u8]) -> Option<usize> {
    let rest = s.strip_prefix(b" ")?;
    let word_end = |from: usize| {
        let mut n = from;
        while rest
            .get(n)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'.')
        {
            n += 1;
        }
        while n > from && rest[n - 1] == b'.' {
            n -= 1;
        }
        n
    };
    let n = if let Some(after) = rest.strip_prefix("§".as_bytes()) {
        let len = "§".len();
        let end = word_end(len);
        (end > len && after.first().is_some_and(u8::is_ascii_digit)).then_some(end)?
    } else if rest.starts_with(b"step ") {
        let end = word_end(5);
        (end > 5 && rest[5..end].iter().all(u8::is_ascii_digit)).then_some(end)?
    } else {
        let letters = rest.iter().take_while(|b| b.is_ascii_uppercase()).count();
        let digits = rest[letters..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        let end = letters + digits;
        let bounded = !rest.get(end).is_some_and(|b| b.is_ascii_alphanumeric());
        ((1..=2).contains(&letters) && digits > 0 && bounded).then_some(end)?
    };
    Some(n + 1)
}

pub fn scan(text: &str) -> Vec<Cite> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find("LLP ") {
        let at = from + found;
        from = at + 4;
        if at > 0 && (b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_') {
            continue;
        }
        let mut start = at + 4;
        while let Some(len) = number_len(&b[start..]) {
            let end = start + len;
            let section_end = section_len(&b[end..]).map(|n| end + n);
            out.push(Cite {
                number: text[start..end].to_string(),
                section: section_end.map(|s| text[end + 1..s].to_string()),
                start,
                end,
            });
            let after = section_end.unwrap_or(end);
            from = after;
            let joined = [", ", " and ", " or "]
                .iter()
                .find(|j| text[after..].starts_with(*j));
            match joined {
                Some(j) => start = after + j.len(),
                None => break,
            }
        }
    }
    debug_assert!(out.iter().all(|c| is_number(&c.number)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<(String, Option<String>)> {
        scan(text)
            .into_iter()
            .map(|c| (c.number, c.section))
            .collect()
    }

    fn c(n: &str, s: Option<&str>) -> (String, Option<String>) {
        (n.to_string(), s.map(str::to_string))
    }

    #[test]
    fn numbers_sections_and_lists_are_read() {
        assert_eq!(
            read("held (LLP 1172.025 A4, P15) and LLP 1177 §5. See LLP 1172.004 step 15."),
            [
                c("1172.025", Some("A4")),
                c("1177", Some("§5")),
                c("1172.004", Some("step 15"))
            ]
        );
        assert_eq!(
            read("LLP 1172.000, 1172.001 and 1035.005.002 E19, then"),
            [
                c("1172.000", None),
                c("1172.001", None),
                c("1035.005.002", Some("E19"))
            ]
        );
        assert_eq!(read("LLP 1177 §7a's row"), [c("1177", Some("§7a"))]);
        assert_eq!(read("LLP 1177."), [c("1177", None)]);
    }

    #[test]
    fn what_is_not_a_citation_is_skipped() {
        assert_eq!(read("XLLP 1177, LLP {number}, LLP 117, LLP 11770"), []);
        assert_eq!(
            read("LLP 1177 Ea4 LLP 1001 ABC1"),
            [c("1177", None), c("1001", None)]
        );
        assert_eq!(read("LLP 1172.05"), [c("1172", None)]);
    }

    #[test]
    fn offsets_name_the_number() {
        let text = "x LLP 1177 §2";
        let cite = &scan(text)[0];
        assert_eq!(&text[cite.start..cite.end], "1177");
    }
}
