// The styled kept pair's shared platform (`tests/linking/kept.rs`): the host measures every
// resolved run and paragraph, as a host whose text is the platform's does.
struct Styled;
impl StyledPlatform for Styled {
    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        let size = request.runs.first().map_or(17., |run| run.style.font_size);
        Metrics {
            width: 40.,
            height: size,
            baseline: size,
        }
    }
}
