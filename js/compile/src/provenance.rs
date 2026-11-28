use super::*;
use exact_js_syntax::modules::Graph;

/// Build-side source ranges indexed by the function and instruction ordinals
/// in a VM stack. The ranges are carried separately from verified bytecode.
#[derive(Default)]
pub struct Provenance(Vec<Vec<Option<(usize, Span)>>>);

impl Provenance {
    pub(super) fn record(&mut self, positions: Vec<Option<(usize, Span)>>) {
        self.0.push(positions);
    }

    pub fn position(&self, function: usize, instruction: usize) -> Option<(usize, Span)> {
        self.0.get(function)?.get(instruction).copied().flatten()
    }
}

pub fn compile_graph_with_provenance<'a>(
    graph: &'a Graph,
    entries: &[HostEntry<'a>],
) -> Result<(BytecodeArtifact, Provenance)> {
    exact_js_syntax::nesting::on_large_stack(|| {
        let mut compiler = Compiler::new(&graph.program);
        install_entries(&mut compiler, graph, entries)?;
        compiler.provenance = Some(Provenance::default());
        compiler.graph_with_provenance(graph)
    })
}

fn install_entries<'a>(
    compiler: &mut Compiler<'a>,
    graph: &'a Graph,
    entries: &[HostEntry<'a>],
) -> Result<()> {
    for &entry in entries {
        let found = graph
            .parts
            .iter()
            .find(|part| part.name == entry.module)
            .and_then(|part| {
                part.body.iter().find_map(|stmt| {
                    let StmtKind::Function(id, function) = &stmt.kind else {
                        return None;
                    };
                    (graph.program.symbols[*id].name == entry.name).then_some((*id, function))
                })
            });
        let Some((id, function)) = found else {
            return compiler.err(
                Span::default(),
                format!("Missing host entry {} in {}", entry.name, entry.module),
            );
        };
        let plain = !function.asynchronous
            && !function.generator
            && function.rest.is_none()
            && function.body.is_empty()
            && function.params.len() == entry.arguments as usize
            && function
                .params
                .iter()
                .all(|p| matches!(p.kind, PatternKind::Id(_)));
        if !plain || compiler.host_entries.insert(id, entry).is_some() {
            return compiler.err(
                Span::default(),
                format!("Invalid host entry {} in {}", entry.name, entry.module),
            );
        }
    }
    Ok(())
}
