impl<'m, 's, 'a> Lower<'m, 's, 'a> {
    pub(crate) fn init_import_meta(&mut self) -> Result<()> {
        let meta_reg = self.synth_locals[&SynthId::ImportMeta];
        let mark = self.mark();
        let obj_ctor = self.alloc()?;
        self.get_global(obj_ctor, "Object")?;
        let create_fn = self.alloc()?;
        self.get_id(create_fn, obj_ctor, "create")?;
        let null_reg = self.alloc()?;
        self.emit(Opcode::LoadNull, &[null_reg]);
        self.call_registers(meta_reg, create_fn, Some(obj_ctor), &[null_reg])?;
        let url_reg = self.alloc()?;
        let url = self.analysis.module_url.clone();
        self.string(url_reg, &url);
        self.put_id(meta_reg, "url", url_reg)?;
        self.release(mark);
        Ok(())
    }

    pub(crate) fn emit_module_dep_prologue(&mut self) -> Result<()> {
        if self.analysis.module_static_deps.is_empty() {
            return Ok(());
        }
        let deps = self.analysis.module_static_deps.clone();
        let num_modules = self.analysis.num_modules;
        let mark = self.mark();
        let mods = self.synth_reg(SynthId::ModulesArray)?;
        let run_idx = self.alloc()?;
        self.number(run_idx, num_modules as f64)?;
        let run_dep = self.alloc()?;
        self.emit(Opcode::GetByVal, &[run_dep, mods, run_idx]);

        let mut async_slots = Vec::new();
        let step_mark = self.mark();
        for (dep_id, dep_is_async) in deps {
            let id_reg = self.alloc()?;
            self.number(id_reg, dep_id as f64)?;
            let res = self.alloc()?;
            self.emit(Opcode::Call1, &[res, run_dep, id_reg]);
            if dep_is_async {
                let slot = self.spill(res)?;
                async_slots.push(slot);
            }
            self.release(step_mark);
        }
        self.release(mark);

        for slot in async_slots {
            let m = self.mark();
            let p_reg = self.alloc()?;
            self.load_spill(p_reg, slot)?;
            let ign = self.alloc()?;
            self.emit_suspend_reg(p_reg, ign, 0)?;
            self.release(m);
        }
        Ok(())
    }

    pub(crate) fn emit_import_expr(&mut self, ie: &ImportExpression<'a>, dst: u8) -> Result<()> {
        if let Some(&target_mod_id) = self.analysis.module_dynamic_imports.get(&ie.span.start) {
            let mark = self.mark();
            let mods = self.synth_reg(SynthId::ModulesArray)?;
            let fn_idx = self.alloc()?;
            self.number(fn_idx, (self.analysis.num_modules + 1) as f64)?;
            let loader = self.alloc()?;
            self.emit(Opcode::GetByVal, &[loader, mods, fn_idx]);
            let id_reg = self.alloc()?;
            self.number(id_reg, target_mod_id as f64)?;
            self.emit(Opcode::Call1, &[dst, loader, id_reg]);
            self.release(mark);
            return Ok(());
        }
        // Non-literal or unbundled dynamic import(expr): evaluate specifier inside try/catch,
        // then reject with TypeError per capability-safe mode.
        let mark = self.mark();
        let try_start = self.ir.label();
        let try_end = self.ir.label();
        let catch_lbl = self.ir.label();
        let err_reg = self.alloc()?;

        self.ir.bind(try_start);
        let spec_reg = self.alloc()?;
        self.expr_into(&ie.source, spec_reg)?;
        self.throw_error(
            "TypeError",
            "dynamic runtime module loading is disabled in capability-safe mode",
        )?;
        self.ir.bind(try_end);

        self.ir.bind(catch_lbl);
        let p_ctor = self.alloc()?;
        self.get_global(p_ctor, "Promise")?;
        let rej_fn = self.alloc()?;
        self.get_id(rej_fn, p_ctor, "reject")?;
        self.call_registers(dst, rej_fn, Some(p_ctor), &[err_reg])?;
        self.ir.handler(try_start, try_end, catch_lbl, err_reg);
        self.release(mark);
        Ok(())
    }

    pub(crate) fn emit_module_export_defs(&mut self) -> Result<()> {
        if self.analysis.module_exports.is_empty() {
            return Ok(());
        }
        let mark = self.mark();
        let mods = self.synth_reg(SynthId::ModulesArray)?;
        let idx = self.alloc()?;
        self.number(idx, self.analysis.module_id as f64)?;
        let ns = self.alloc()?;
        self.emit(Opcode::GetByVal, &[ns, mods, idx]);
        let obj = self.alloc()?;
        self.get_global(obj, "Object")?;
        let def = self.alloc()?;
        self.get_id(def, obj, "defineProperty")?;

        let exports = self.analysis.module_exports.clone();
        let item_mark = self.mark();
        for (exp, getter_fn) in exports {
            let exported_name = match &exp {
                ModuleExport::Local { exported_name, .. } => exported_name.as_str(),
                ModuleExport::DefaultExpr => "default",
                ModuleExport::Indirect { exported_name, .. } => exported_name.as_str(),
                ModuleExport::Namespace { exported_name, .. } => exported_name.as_str(),
                ModuleExport::CjsDefault { exported_name, .. } => exported_name.as_str(),
                ModuleExport::CjsNamed { exported_name, .. } => exported_name.as_str(),
            };
            let key = self.alloc()?;
            self.string(key, exported_name);
            let getter = self.alloc()?;
            self.closure(getter, getter_fn)?;
            let desc = self.alloc()?;
            self.emit(Opcode::NewObject, &[desc, 2]);
            let t = self.alloc()?;
            self.emit(Opcode::LoadTrue, &[t]);
            self.put_id(desc, "enumerable", t)?;
            self.put_id(desc, "get", getter)?;
            let ign = self.alloc()?;
            self.call_registers(ign, def, Some(obj), &[ns, key, desc])?;
            self.release(item_mark);
        }
        self.release(mark);
        Ok(())
    }

    fn compile_module_export_getter(&mut self, idx: u16) -> Result<()> {
        let exp = self.analysis.module_exports[idx as usize].0.clone();
        let dst = self.alloc()?;
        match exp {
            ModuleExport::Local { symbol, .. } => {
                let name = self.analysis.scoping.symbol_name(symbol).to_string();
                self.load_binding(dst, Some(symbol), &name)?;
            }
            ModuleExport::DefaultExpr => {
                self.load_synth(dst, SynthId::ModuleDefault)?;
            }
            ModuleExport::Indirect {
                dep_mod,
                remote_name,
                ..
            } => {
                let mods = self.synth_reg(SynthId::ModulesArray)?;
                let i = self.alloc()?;
                self.number(i, dep_mod as f64)?;
                let ns = self.alloc()?;
                self.emit(Opcode::GetByVal, &[ns, mods, i]);
                self.get_id(dst, ns, &remote_name)?;
            }
            ModuleExport::Namespace { dep_mod, .. } => {
                let mods = self.synth_reg(SynthId::ModulesArray)?;
                let i = self.alloc()?;
                self.number(i, dep_mod as f64)?;
                self.emit(Opcode::GetByVal, &[dst, mods, i]);
            }
            ModuleExport::CjsDefault { dep_mod, .. } => {
                let mods = self.synth_reg(SynthId::ModulesArray)?;
                let ci = self.alloc()?;
                self.number(ci, (self.analysis.num_modules + 2) as f64)?;
                let cjs_arr = self.alloc()?;
                self.emit(Opcode::GetByVal, &[cjs_arr, mods, ci]);
                let i = self.alloc()?;
                self.number(i, dep_mod as f64)?;
                let mod_obj = self.alloc()?;
                self.emit(Opcode::GetByVal, &[mod_obj, cjs_arr, i]);
                self.get_id(dst, mod_obj, "exports")?;
            }
            ModuleExport::CjsNamed {
                dep_mod, prop_name, ..
            } => {
                let mods = self.synth_reg(SynthId::ModulesArray)?;
                let ci = self.alloc()?;
                self.number(ci, (self.analysis.num_modules + 2) as f64)?;
                let cjs_arr = self.alloc()?;
                self.emit(Opcode::GetByVal, &[cjs_arr, mods, ci]);
                let i = self.alloc()?;
                self.number(i, dep_mod as f64)?;
                let mod_obj = self.alloc()?;
                self.emit(Opcode::GetByVal, &[mod_obj, cjs_arr, i]);
                let exp = self.alloc()?;
                self.get_id(exp, mod_obj, "exports")?;
                self.get_id(dst, exp, &prop_name)?;
            }
        }
        self.emit(Opcode::Ret, &[dst]);
        Ok(())
    }
}
