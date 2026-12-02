use super::*;

impl Run {
    /// Answers requests in key order, each a key and the position of its answer, and
    /// marks each request whose key the run holds, as a put or a delete, with `HELD`. Each
    /// page the requests reach is read once, and each block whose filter admits one.
    pub(crate) fn points<F: FileLayer>(
        &self,
        files: &mut F,
        mut requests: &mut [(&[u8], usize)],
        answers: &mut [Option<Vec<u8>>],
        wide: Option<Rc<Wide>>,
        #[cfg(unix)] mut read: impl FnMut(
            &mut F,
            &Entry<'_>,
            Source<'_>,
            &mut [(&[u8], usize)],
            &mut [Option<Vec<u8>>],
        ) -> Result<(), Refusal>,
        #[cfg(test)] defect: Defect,
    ) -> Result<(), Refusal> {
        let mut path = Path {
            wide,
            ..Path::default()
        };
        while let Some(&(key, _)) = requests.first() {
            let mut count = 1;
            if self.seek(
                files,
                &mut path,
                Seek::Key(key),
                true,
                #[cfg(test)]
                defect,
            )? {
                let (block, next) = path.block().ok_or_else(invalid)?;
                count = requests
                    .iter()
                    .take_while(|(key, _)| next.is_none_or(|next| *key < next))
                    .count()
                    .max(1);
                // A block above 4,096 bytes holds one key, so the run holds no other key
                // there: the block is not read and an older run is asked for that key.
                let reached = if block.length as usize > BLOCK_BYTES {
                    requests
                        .iter()
                        .take_while(|(key, _)| *key == block.first)
                        .count()
                } else {
                    count
                };
                #[cfg(test)]
                if defect == Defect::LongBlockHolds {
                    for request in &mut requests[reached..count] {
                        request.1 = HELD;
                    }
                }
                let group = &mut requests[..reached];
                let admitted = group.iter().any(|(key, _)| admits(block.filter, key));
                #[cfg(test)]
                let admitted = admitted || (defect == Defect::NoFilter && reached != 0);
                if admitted {
                    let source = (next, path.wide.as_deref(), None);
                    #[cfg(unix)]
                    read(files, &block, source, group, answers)?;
                    #[cfg(not(unix))]
                    self.read_points(
                        files,
                        &block,
                        source,
                        group,
                        answers,
                        #[cfg(test)]
                        defect,
                    )?;
                }
            }
            requests = &mut std::mem::take(&mut requests)[count..];
        }
        Ok(())
    }
}
