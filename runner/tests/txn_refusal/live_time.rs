impl LiveTimes {
    pub(super) fn refusal_bytes(&self) -> String {
        format!(
            "{:?}",
            self.0
                .iter()
                .map(|(id, v)| {
                    let Live {
                        props,
                        due,
                        text,
                        reserve,
                        value,
                        reservation_key,
                        context,
                        duration_shape,
                    } = v;
                    (
                        id,
                        props,
                        due,
                        text,
                        reserve,
                        value,
                        reservation_key,
                        context,
                        duration_shape,
                    )
                })
                .collect::<Vec<_>>()
        )
    }
}
