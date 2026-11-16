use super::*;
impl Session {
    pub fn image_post<E: Into<Event>>(&mut self, event: E) -> bool {
        self.post(event.into())
    }
    pub fn image_result<R: Into<Result<(), String>>>(&mut self, result: R) -> bool {
        self.record(result.into())
    }
}
