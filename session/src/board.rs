//! One board per session, replayed through its own operations (LLP 1172.025 A2a).
use super::*;
use exact_studio::api::{Bounds, Op as BoardOp, Studio};

impl<E: crate::Carries + Resolved + Provenance> state::State<E> {
    pub fn studio(&mut self, op: BoardOp, bounds: Option<Bounds>) -> Result<api::Answer, Refused> {
        let record = Op::Studio {
            op: op.clone(),
            bounds,
        };
        let edit = matches!(op, BoardOp::Edit { .. });
        if edit {
            if let Some(app) = &self.app {
                if contract::design_path(&app.join("app.contract")) != self.design {
                    return Err(Refused::new(
                        Code::EditRefused,
                        "The selected design changed since launch. Reopen the app before editing.",
                    ));
                }
            }
            self.check_saved_design()
                .map_err(|error| Refused::new(Code::EditRefused, error))?;
        }
        let before = self
            .design
            .as_ref()
            .filter(|_| edit)
            .map(std::fs::read)
            .transpose()
            .map_err(|e| Refused::new(Code::Malformed, e.to_string()))?;
        if self.board.is_none() {
            self.board = Some(self.fresh_board(bounds.unwrap_or(Bounds::DECLARED))?);
        } else if bounds.is_some() {
            return Err(Refused::new(
                Code::Malformed,
                "bounds belong to the first board declaration; reopen a session to change them",
            ));
        }
        let said = self.board.as_mut().expect("created").call(op);
        if said.is_ok() {
            if let (Some(before), Some(path)) = (before, &self.design) {
                let written = std::fs::read(path)
                    .map_err(|e| Refused::new(Code::Malformed, e.to_string()))?;
                self.kept = Some((self.kept.take().map_or(before, |k| k.0), written));
                self.authored = self.app.as_deref().map(crate::authored::Sources::read);
            }
            self.journal_call(record);
        }
        Ok(api::Answer::Studio(said))
    }
    fn fresh_board(&self, bounds: Bounds) -> Result<exact_studio::Board, Refused> {
        let (app, config) = (self.app.as_deref(), self.board_config.as_ref());
        let (Some(app), Some((dir, hosts))) = (app, config) else {
            return Err(Refused::new(
                Code::NoHost,
                "a board needs the session's app and carrier registry",
            ));
        };
        let generation = self.board_generation.get();
        self.board_generation.set(generation + 1);
        exact_studio::Board::new(
            app,
            &dir.join(generation.to_string()),
            Arc::new(hosts.clone()),
            bounds,
        )
        .map_err(|r| Refused::new(Code::NotReproduced, format!("{}; {}", r.message, r.fix)))
    }
    pub(super) fn replay_board(
        &self,
        cursor: usize,
    ) -> Result<Option<exact_studio::Board>, Refused> {
        let mut board = None;
        for (_, record) in &self.between[..cursor] {
            if let Some(Op::Studio { op, bounds }) = record.call() {
                if board.is_none() {
                    board = Some(self.fresh_board(bounds.unwrap_or(Bounds::DECLARED))?);
                }
                let said = board.as_mut().expect("created").call(op.clone());
                said.map_err(|r| {
                    Refused::new(
                        Code::NotReproduced,
                        format!(
                            "board replay refused {}: {}; {}",
                            serde_json::to_string(&r.code).unwrap(),
                            r.message,
                            r.fix
                        ),
                    )
                })?;
            }
        }
        Ok(board)
    }
}
