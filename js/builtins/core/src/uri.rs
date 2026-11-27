//! The global URI functions share the Encode and Decode algorithms in
//! ECMA-262 §19.2.6. The caller meters the input and each output emission.

fn reserved(byte: u8) -> bool {
    b";/?:@&=+$,#".contains(&byte)
}

fn escaped_byte(input: &[u16]) -> Option<u8> {
    let [37, high, low, ..] = input else {
        return None;
    };
    let hex = |unit| char::from_u32(u32::from(unit))?.to_digit(16);
    Some((hex(*high)? * 16 + hex(*low)?) as u8)
}

pub fn transform<E>(
    input: &[u16],
    encode: bool,
    component: bool,
    mut emit: impl FnMut(&[u16]) -> Result<(), E>,
) -> Result<bool, E> {
    if encode {
        for scalar in char::decode_utf16(input.iter().copied()) {
            let Ok(scalar) = scalar else { return Ok(false) };
            let mut utf8 = [0; 4];
            for &byte in scalar.encode_utf8(&mut utf8).as_bytes() {
                if byte.is_ascii_alphanumeric()
                    || b"-_.!~*'()".contains(&byte)
                    || !component && reserved(byte)
                {
                    emit(&[u16::from(byte)])?;
                } else {
                    let digits = b"0123456789ABCDEF";
                    emit(&[
                        37,
                        u16::from(digits[(byte >> 4) as usize]),
                        u16::from(digits[(byte & 15) as usize]),
                    ])?;
                }
            }
        }
        return Ok(true);
    }

    let mut remaining = input;
    while let Some((&unit, tail)) = remaining.split_first() {
        if unit != 37 {
            emit(&[unit])?;
            remaining = tail;
            continue;
        }
        let Some(first) = escaped_byte(remaining) else {
            return Ok(false);
        };
        let length = match first {
            0..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return Ok(false),
        };
        let Some(escape) = remaining.get(..3 * length) else {
            return Ok(false);
        };
        if length == 1 && !component && reserved(first) {
            emit(escape)?;
        } else {
            let mut bytes = [0; 4];
            for (to, from) in bytes.iter_mut().zip(escape.chunks_exact(3)) {
                let Some(byte) = escaped_byte(from) else {
                    return Ok(false);
                };
                *to = byte;
            }
            let Ok(text) = std::str::from_utf8(&bytes[..length]) else {
                return Ok(false);
            };
            for scalar in text.chars() {
                emit(scalar.encode_utf16(&mut [0; 2]))?;
            }
        }
        remaining = &remaining[escape.len()..];
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_output_work_is_bounded_by_input_units() {
        for n in [64, 512, 4096] {
            let input = vec![0xe9; n];
            for seed in [1, 3] {
                let mut emitted = 0;
                let time = std::time::Instant::now();
                assert!(transform(&input, true, true, |part| {
                    emitted += seed * part.len();
                    Ok::<(), ()>(())
                })
                .unwrap());
                assert_eq!(emitted <= 12 * n, seed == 1);
                assert_eq!(emitted, seed * 6 * n);
                println!(
                    "{n} input units, {emitted} emitted units, {:?}",
                    time.elapsed()
                );
            }
        }
    }
}
