use crate::{disk::Op, Crash, Image, Random};
use std::{collections::BTreeMap, rc::Rc};

pub struct States {
    pub exhaustive: bool,
    pub images: BTreeMap<Image, String>,
    #[cfg(debug_assertions)]
    pub histories: usize,
}

impl Crash {
    /// The bound counts attempted histories, including ones that converge.
    pub fn states(&self, seed: u64, bound: usize, samples: usize) -> States {
        let mut images = BTreeMap::new();
        let mut remaining = bound;
        let mut order: Vec<_> = (0..self.ops.len()).collect();
        let exhaustive = order.len() <= 32
            && self.walk(
                &mut order,
                self.base.clone(),
                "-",
                &mut remaining,
                &mut images,
            );
        #[cfg(debug_assertions)]
        let mut replays = 0;
        if !exhaustive {
            order.sort_unstable();
            let full = |i: usize| (i, vec![b'1'; self.ops[i].1.units()]);
            let hidden = |i: usize| matches!(self.ops[i].1, Op::LoseName);
            let mut save = |steps: &mut dyn Iterator<Item = (usize, Vec<u8>)>| {
                let mut image = self.base.clone();
                let mut choices = "-".to_owned();
                for (i, modes) in steps {
                    self.apply(&mut image, i, &modes);
                    choices = append(&choices, i, &modes);
                }
                images.entry(image).or_insert(choices);
                #[cfg(debug_assertions)]
                {
                    replays += 1;
                }
            };
            save(&mut order.iter().copied().filter(|&i| !hidden(i)).map(full));
            save(&mut order.iter().copied().filter(|&i| hidden(i)).map(full));
            for &i in &order {
                let (file, op) = &self.ops[i];
                match op {
                    Op::Write(..) => {
                        save(&mut std::iter::once(full(i)));
                        let mut prefix = vec![b'0'; op.units()];
                        for unit in 0..op.units() {
                            for mode in b'2'..=op.last_mode(unit) {
                                prefix[unit] = mode;
                                let mut modes = prefix.clone();
                                if mode == b'2' {
                                    modes[..unit].fill(b'0');
                                }
                                save(&mut std::iter::once((i, modes)));
                            }
                            prefix[unit] = b'1';
                        }
                    }
                    Op::Resize(_) => {
                        save(&mut std::iter::once(full(i)));
                        save(
                            &mut std::iter::once(full(i)).chain(
                                (0..i)
                                    .filter(|&j| {
                                        self.ops[j].0 == *file
                                            && matches!(self.ops[j].1, Op::Write(..))
                                    })
                                    .map(full),
                            ),
                        );
                    }
                    _ => {}
                }
            }
            let mut rng = Random(seed);
            for _ in 0..samples {
                for i in (1..order.len()).rev() {
                    order.swap(i, rng.below(i + 1));
                }
                save(&mut order.iter().filter_map(|&i| {
                    if rng.below(2) == 0 {
                        return None;
                    }
                    let op = &self.ops[i].1;
                    let modes = (0..op.units())
                        .map(|unit| {
                            b'0' + rng.below(usize::from(op.last_mode(unit) - b'0' + 1)) as u8
                        })
                        .collect();
                    Some((i, modes))
                }));
            }
        }
        States {
            exhaustive,
            images,
            #[cfg(debug_assertions)]
            histories: bound - remaining + replays,
        }
    }

    pub fn resolve(&self, choices: &str) -> Option<Image> {
        let mut image = self.base.clone();
        let mut used = vec![false; self.ops.len()];
        if choices != "-" {
            for choice in choices.split(',') {
                let (index, modes) = choice.split_once(':')?;
                let i = index.parse::<usize>().ok()?;
                if *used.get(i)?
                    || modes.len() != self.ops[i].1.units()
                    || !modes
                        .bytes()
                        .enumerate()
                        .all(|(unit, mode)| (b'0'..=self.ops[i].1.last_mode(unit)).contains(&mode))
                {
                    return None;
                }
                used[i] = true;
                self.apply(&mut image, i, modes.as_bytes());
            }
        }
        Some(image)
    }

    /// A corruption probe changes one already flushed byte on the recovery branch.
    pub fn flipped(&self, file: u32, at: u64, bit: u8) -> Option<Self> {
        let mut crash = self.clone();
        let byte = Rc::make_mut(crash.base.get_mut(&file)?).get_mut(usize::try_from(at).ok()?)?;
        *byte ^= 1u8.checked_shl(bit.into())?;
        Some(crash)
    }

    fn apply(&self, image: &mut Image, i: usize, modes: &[u8]) {
        let (file, op) = &self.ops[i];
        if matches!(op, Op::LoseName | Op::Remove) {
            image.remove(file);
        } else if let Some(data) = image
            .get_mut(file)
            .filter(|_| modes.is_empty() || modes.iter().any(|&mode| mode != b'0'))
        {
            op.apply(Rc::make_mut(data), modes);
        }
    }

    fn walk(
        &self,
        order: &mut [usize],
        image: Image,
        choices: &str,
        remaining: &mut usize,
        images: &mut BTreeMap<Image, String>,
    ) -> bool {
        if *remaining == 0 {
            return false;
        }
        *remaining -= 1;
        images
            .entry(image.clone())
            .or_insert_with(|| choices.to_owned());
        for j in 0..order.len() {
            order.swap(0, j);
            let i = order[0];
            let mut modes = vec![b'0'; self.ops[i].1.units()];
            if let Some(first) = modes.first_mut() {
                *first = b'1';
            }
            loop {
                if *remaining == 0 {
                    return false;
                }
                let mut next = image.clone();
                self.apply(&mut next, i, &modes);
                if !self.walk(
                    &mut order[1..],
                    next,
                    &append(choices, i, &modes),
                    remaining,
                    images,
                ) {
                    return false;
                }
                let Some(digit) = modes.iter_mut().enumerate().find_map(|(unit, digit)| {
                    if *digit == self.ops[i].1.last_mode(unit) {
                        *digit = b'0';
                        None
                    } else {
                        Some(digit)
                    }
                }) else {
                    break;
                };
                *digit += 1;
            }
            order.swap(0, j);
        }
        true
    }
}

fn append(before: &str, op: usize, modes: &[u8]) -> String {
    let prefix = if before == "-" {
        String::new()
    } else {
        format!("{before},")
    };
    format!("{prefix}{op}:{}", String::from_utf8_lossy(modes))
}
