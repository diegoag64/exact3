//! Compile-time declaration decisions share the plan-bound development envelope.
use super::SourceMap;
use contract_syntax::Span;
use serde_json::{json, Value};
impl SourceMap {
    pub(super) fn selection_range(&self, span: Span) -> Result<Value, String> {
        let end = self.sites.extents.get(&span).copied().unwrap_or(span);
        let path = self
            .sources
            .home(span.source_id as usize)
            .filter(|p| super::public_path(p))
            .ok_or("selection source needs a public identity")?;
        let text = &self.sources.texts[span.source_id as usize];
        let offset = |line: u32, col: u32| -> Result<usize, String> {
            Ok(std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .nth(line.checked_sub(1).ok_or("invalid selection line")? as usize)
                .ok_or("invalid selection line")?
                + col.checked_sub(1).ok_or("invalid selection column")? as usize)
        };
        Ok(
            json!({"file":path,"start":offset(span.line,span.col)?,"end":offset(end.line,end.end_col)?,"line":span.line,"col":span.col,"end_line":end.line,"end_col":end.end_col}),
        )
    }
    pub(super) fn selection_sites(&self, bytes: &[u8]) -> Result<Value, String> {
        let plan = exact_plan::Plan::decode(bytes).map_err(|e| e.to_string())?;
        let tokens = self.token_selections(&plan)?;
        let mut rows = serde_json::Map::new();
        for s in &self.sites.selections {
            let candidates = s
                .candidates
                .iter()
                .map(|s| self.selection_range(*s))
                .collect::<Result<Vec<_>, _>>()?;
            let inputs=s.inputs.iter().map(|(name,span,code)| Ok(json!({"name":name,"range":self.selection_range(*span)?,"code":[code.offset,code.len]}))).collect::<Result<Vec<_>,String>>()?;
            rows.insert(s.key.to_string(),json!({"candidates":candidates,"winner":[s.winner.offset,s.winner.len],"guards":s.guards.iter().map(|c|[c.offset,c.len]).collect::<Vec<_>>(),"inputs":inputs}));
        }
        if rows.is_empty() && tokens.as_object().is_none_or(|t| t.is_empty()) {
            return Ok(Value::Null);
        }
        let mut out = json!({"rows":rows,"tokens":tokens});
        if let Some(program) = &self.sites.selection_program {
            out["program"] = json!(program.encode());
        }
        Ok(out)
    }
}

impl SourceMap {
    fn token_selections(&self, plan: &exact_plan::Plan) -> Result<Value, String> {
        let mut tokens = serde_json::Map::new();
        for (source, text) in self.sources.texts.iter().enumerate() {
            if !self
                .sources
                .home(source)
                .is_some_and(|p| p.ends_with(".forma"))
            {
                continue;
            }
            let design = exact_forma::parse(text).map_err(|e| format!("{e:?}"))?;
            if !design.tokens.iter().any(|t| !t.whens.is_empty()) {
                continue;
            }
            let folded = exact_forma::traced(|| {
                exact_forma::check_design(design.clone(), &contract_lower::forma_vocab())
            })
            .map_err(|e| format!("{e:?}"))?;
            let range = |line: u32, col: u32| {
                self.selection_range(Span {
                    source_id: source as u32,
                    line,
                    col,
                    end_col: text
                        .lines()
                        .nth(line as usize - 1)
                        .ok_or("missing token line")?
                        .len() as u32
                        + 1,
                })
            };
            for (id, p) in plan.theme.iter().enumerate() {
                let name = plan.str(p.name);
                let Some(index) = folded.tokens.iter().position(|t| t.name == name) else {
                    continue;
                };
                let Some(token) = design.tokens.iter().find(|t| t.name.value == name) else {
                    continue;
                };
                let mut candidates = vec![range(token.name.line, token.name.col)?];
                for w in &token.whens {
                    candidates.push(range(w.line, w.col)?)
                }
                let mut tuples = vec![];
                for tuple in 0..folded.tuples {
                    let mut sides = vec![];
                    for side in 0..2 {
                        let winner = folded.tokens[index].by_tuple.selected[tuple][side]
                            .map_or(0, |i| i + 1);
                        let mut links = vec![];
                        fn walk(
                            index: usize,
                            tuple: usize,
                            side: usize,
                            folded: &exact_forma::Folding,
                            range: &impl Fn(u32, u32) -> Result<Value, String>,
                            seen: &mut Vec<usize>,
                            links: &mut Vec<Value>,
                        ) -> Result<(), String> {
                            if seen.contains(&index) {
                                return Ok(());
                            }
                            seen.push(index);
                            let checked = &folded.tokens[index];
                            let t = folded
                                .design
                                .tokens
                                .iter()
                                .find(|t| t.name.value == checked.name)
                                .ok_or("selected token has no declaration")?;
                            let which = checked.by_tuple.selected[tuple][side];
                            let (line, col, value) = match which {
                                Some(i) => {
                                    let w = &t.whens[i];
                                    (w.line, w.col, &w.value.value)
                                }
                                None => (t.name.line, t.name.col, &t.value.value),
                            };
                            links.push(range(line, col)?);
                            for word in
                                value.split(|c: char| !c.is_alphanumeric() && !"._-".contains(c))
                            {
                                if let Some(i) = folded.tokens.iter().position(|t| t.name == word) {
                                    walk(i, tuple, side, folded, range, seen, links)?
                                }
                            }
                            Ok(())
                        }
                        walk(index, tuple, side, &folded, &range, &mut vec![], &mut links)?;
                        sides.push(json!({"winner":winner,"links":links}));
                    }
                    tuples.push(sides);
                }
                tokens.insert(
                    id.to_string(),
                    json!({"candidates":candidates,"tuples":tuples}),
                );
            }
        }
        Ok(Value::Object(tokens))
    }
}

impl super::DevelopmentTable {
    /// State and resource paths read by a compiler selection, through derives.
    pub fn selection_reads(
        plan: &exact_plan::Plan,
        code: exact_plan::Code,
    ) -> Result<Vec<String>, String> {
        use exact_plan::Opcode;
        let mut todo = vec![code];
        let mut seen = std::collections::BTreeSet::new();
        let mut out = vec![];
        while let Some(code) = todo.pop() {
            for i in exact_runner::vm::instructions(plan.read_code(plan.code(code)).0) {
                let i = i.map_err(|e| format!("{e:?}"))?;
                let n = i.args[0] as usize;
                match i.op {
                    Opcode::LoadSlot => {
                        out.extend(plan.slots.get(n).map(|s| plan.str(s.name).to_string()))
                    }
                    Opcode::LoadDerive if seen.insert(n) => {
                        todo.extend(plan.derives.get(n).map(|d| d.body))
                    }
                    Opcode::LoadResource
                    | Opcode::PendingResource
                    | Opcode::FailedResource
                    | Opcode::CurrentResource
                    | Opcode::FailureResource => {
                        out.extend(plan.resources.get(n).map(|r| plan.str(r.name).to_string()))
                    }
                    Opcode::PendingMutation | Opcode::FailedMutation | Opcode::FailureMutation => {
                        out.extend(plan.mutations.get(n).map(|m| plan.str(m.name).to_string()))
                    }
                    _ => {}
                }
            }
        }
        out.sort();
        out.dedup();
        Ok(out)
    }
}
