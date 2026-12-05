impl<'a> Analysis<'a> {
    pub fn symbol(&self, id: &IdentifierReference<'_>) -> Option<SymbolId> {
        id.reference_id
            .get()
            .and_then(|r| self.scoping.get_reference(r).symbol_id())
    }

    pub fn is_cell(&self, symbol: SymbolId) -> bool {
        if self
            .module_exports
            .iter()
            .any(|(e, _)| matches!(e, ModuleExport::Local { symbol: s, .. } if *s == symbol))
        {
            return true;
        }
        if let Some(&owner) = self.owners.get(&symbol)
            && let Some(info) = self.resumable.get(&owner)
        {
            // Immutable simple formal parameters of non-deferred resumables are bound in
            // the outer factory before the driver closure is allocated, so they can be
            // captured by value without a cell allocation or per-read LoadCell.
            let is_by_value_param = !info.defer_params
                && !self.resumable_boxed_lets.contains(&symbol)
                && !self.fn_arguments_target.contains_key(&owner)
                && self.facts.by_value.contains(&symbol)
                && self.functions[owner as usize].params().is_some_and(|params| {
                    params.rest.is_none()
                        && params.items.iter().all(|p| p.initializer.is_none())
                        && params.items.iter().any(|p| {
                            matches!(
                                &p.pattern,
                                BindingPattern::BindingIdentifier(id) if id.symbol_id.get() == Some(symbol)
                            )
                        })
                });
            return !is_by_value_param;
        }
        self.captured.contains(&symbol) && !self.facts.by_value.contains(&symbol)
    }

    pub fn unit_name(&self, id: u16) -> &str {
        if let Unit::ResumableDriver(outer) = self.functions[id as usize] {
            return self.unit_name(outer);
        }
        if let Some(name) = self.fn_names.get(&id) {
            return name.as_str();
        }
        match self.functions[id as usize] {
            Unit::DerivedEmptyConstructor(cid) => self.classes[cid as usize]
                .class
                .id
                .as_ref()
                .map_or("<class>", |id| id.name.as_str()),
            other => other.name(),
        }
    }

    pub fn is_derived_ctor(&self, id: u16) -> bool {
        self.ctor_class
            .get(&id)
            .is_some_and(|&cid| self.classes[cid as usize].has_heritage)
    }

    pub fn needs_tdz(&self, symbol: SymbolId) -> bool {
        self.tdz.contains(&symbol)
    }

    fn compute_tdz(&mut self, nodes: &oxc_semantic::AstNodes<'a>, root: ScopeId) {
        fn collect_pat_syms(pat: &BindingPattern<'_>, out: &mut Vec<SymbolId>) {
            match pat {
                BindingPattern::BindingIdentifier(id) => {
                    if let Some(s) = id.symbol_id.get() {
                        out.push(s);
                    }
                }
                BindingPattern::ObjectPattern(obj) => {
                    for prop in &obj.properties {
                        collect_pat_syms(&prop.value, out);
                    }
                    if let Some(rest) = &obj.rest {
                        collect_pat_syms(&rest.argument, out);
                    }
                }
                BindingPattern::ArrayPattern(arr) => {
                    for elem in arr.elements.iter().flatten() {
                        collect_pat_syms(elem, out);
                    }
                    if let Some(rest) = &arr.rest {
                        collect_pat_syms(&rest.argument, out);
                    }
                }
                BindingPattern::AssignmentPattern(a) => collect_pat_syms(&a.left, out),
            }
        }
        let mut decl_info = HashMap::<SymbolId, (u32, bool)>::new();
        let mut syms = Vec::new();
        for node in nodes.iter() {
            match node.kind() {
                AstKind::VariableDeclarator(d) => {
                    let parent = nodes.parent_node(node.id());
                    let AstKind::VariableDeclaration(decl) = parent.kind() else {
                        continue;
                    };
                    if decl.kind == VariableDeclarationKind::Var {
                        continue;
                    }
                    let grandparent = nodes.parent_kind(parent.id());
                    let (init_done_pos, in_switch) = match grandparent {
                        AstKind::ForInStatement(fi) => (fi.right.span().end, false),
                        AstKind::ForOfStatement(fo) => (fo.right.span().end, false),
                        AstKind::SwitchCase(_) => (d.span.end, true),
                        _ => (d.span.end, false),
                    };
                    syms.clear();
                    collect_pat_syms(&d.id, &mut syms);
                    for &symbol in &syms {
                        decl_info.insert(symbol, (init_done_pos, in_switch));
                    }
                }
                AstKind::Class(c) if c.r#type == ClassType::ClassDeclaration => {
                    if let Some(symbol) = c.id.as_ref().and_then(|id| id.symbol_id.get()) {
                        let in_switch =
                            matches!(nodes.parent_kind(node.id()), AstKind::SwitchCase(_));
                        decl_info.insert(symbol, (c.span.end, in_switch));
                    }
                }
                AstKind::FormalParameter(p) => {
                    syms.clear();
                    collect_pat_syms(&p.pattern, &mut syms);
                    for &symbol in &syms {
                        decl_info.insert(symbol, (p.span.end, false));
                    }
                }
                _ => {}
            }
        }
        let mut root_promotions = Vec::new();
        for (symbol, (init_done_pos, in_switch)) in decl_info {
            let scope = self.scoping.symbol_scope_id(symbol);
            if scope == root {
                let mut needs = false;
                for r in self.scoping.get_resolved_references(symbol) {
                    let r_span = nodes.kind(r.node_id()).span();
                    let r_fn = self.owner(r.scope_id());
                    if r_fn == 0 {
                        if r_span.start < init_done_pos {
                            needs = true;
                            break;
                        }
                    } else if let Unit::Function(f) = self.functions[r_fn as usize]
                        && let Some(fn_sym) = f.id.as_ref().and_then(|id| id.symbol_id.get())
                        && self
                            .all_refs
                            .get(&fn_sym)
                            .is_some_and(|refs| refs.iter().any(|s| s.start < init_done_pos))
                    {
                        needs = true;
                        break;
                    } else if match self.functions[r_fn as usize] {
                        Unit::Arrow(f) => f.span.start < init_done_pos,
                        Unit::Function(f) => f.span.start < init_done_pos,
                        _ => false,
                    } {
                        needs = true;
                        break;
                    }
                }
                if needs {
                    root_promotions.push(symbol);
                    self.tdz.insert(symbol);
                }
                continue;
            }
            let Some(&owner) = self.owners.get(&symbol) else {
                continue;
            };
            let mut needs = false;
            for r in self.scoping.get_resolved_references(symbol) {
                if in_switch {
                    needs = true;
                    break;
                }
                let r_span = nodes.kind(r.node_id()).span();
                let r_fn = self.owner(r.scope_id());
                if r_fn == owner {
                    if r_span.start < init_done_pos {
                        needs = true;
                        break;
                    }
                } else {
                    let mut cur = r_fn;
                    while cur != owner {
                        let before_or_hoisted = match self.functions[cur as usize] {
                            Unit::Function(f) => {
                                f.r#type == FunctionType::FunctionDeclaration
                                    || f.span.start < init_done_pos
                            }
                            Unit::Arrow(f) => f.span.start < init_done_pos,
                            _ => true,
                        };
                        if before_or_hoisted {
                            needs = true;
                            break;
                        }
                        let fn_scope = match self.functions[cur as usize] {
                            Unit::Function(f) => f.scope_id.get().unwrap(),
                            Unit::Arrow(f) => f.scope_id.get().unwrap(),
                            _ => break,
                        };
                        cur = self.owner(self.scoping.scope_parent_id(fn_scope).unwrap());
                    }
                    if needs {
                        break;
                    }
                }
            }
            if needs {
                self.tdz.insert(symbol);
            }
        }
        for symbol in root_promotions {
            self.owners.insert(symbol, 0);
            let ref_scopes = self
                .scoping
                .get_resolved_references(symbol)
                .map(|r| r.scope_id())
                .collect::<Vec<_>>();
            for s in ref_scopes {
                let func = self.owner(s);
                if func != 0 {
                    self.captured.insert(symbol);
                    self.capture(func, symbol);
                }
            }
        }
    }

    pub fn atom_names(&self) -> impl Iterator<Item = String> + '_ {
        self.atoms.iter().cloned()
    }
}
