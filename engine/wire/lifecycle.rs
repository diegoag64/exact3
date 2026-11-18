/// Actions declare lifecycle order; each primitive lowers to the two readers.
pub fn generate(t: &toml::Value) -> (String, String) {
    let mut rs = String::from("impl Reference {");
    let mut js = String::new();
    for (name, row) in t["transition"].as_table().unwrap() {
        let (r, j) = match name.as_str() {
            "owner" => ("fn owner_transition(entry:&mut Entry,owner:Owner)->bool", "static ownerTransition(entry,owner)"),
            "start" => ("pub fn start(&mut self)->u64", "start()"),
            "issue" => ("pub fn issue(&mut self,carrier_generation:u64,source:&str,generation:u64,signature:u64)->Result<u64,Failure>", "issue(carrier_generation,source,generation,signature)"),
            "suspend" => ("pub fn set_suspended(&mut self,suspended:bool)", "setSuspended(suspended)"),
            "cancel" => ("pub fn set_owner(&mut self,correlation:u64,owner:Owner)->bool", "setOwner(correlation,owner)"),
            "spend" => ("fn spend(&mut self,correlation:u64)", "spend(correlation)"),
            "retire" => ("pub fn retire(&mut self,generation:u64,failure:Failure)->Vec<Ended>", "retire(generation,failure)"),
            other => panic!("unknown transition {other}"),
        };
        rs += &format!("{r} {{");
        js += &format!("{j} {{");
        for action in row["actions"].as_array().unwrap() {
            let (r,j) = match action.as_str().unwrap() {
                "apply-owner" => ("if entry.owner==Owner::Gone{return false;}entry.owner=owner;let cancel=matches!(entry.phase,Phase::Live|Phase::Checking)&&matches!(owner,Owner::Inactive|Owner::Gone);if cancel {entry.phase=Phase::Cancelled;}cancel", "if(entry.owner===Owner.Gone)return false;entry.owner=owner;const cancel=(entry.phase===Phase.Live||entry.phase===Phase.Checking)&&(owner===Owner.Inactive||owner===Owner.Gone);if(cancel) entry.phase=Phase.Cancelled;return cancel;"),
                "next-generation" => ("self.last_generation=self.last_generation.checked_add(1).expect(\"generation exhausted; end this session\");", "if(this.lastGeneration===0xffffffffffffffffn)throw Error('generation exhausted; end this session');this.lastGeneration++;"),
                "open-generation" => ("self.generations.insert(self.last_generation,());", "this.generations.set(this.lastGeneration,true);"),
                "return-generation" => ("self.last_generation", "return this.lastGeneration;"),
                "require-generation" => ("if self.generations.get(&carrier_generation).is_none(){return Err(Failure::Retired)}", "if(!this.generations.has(carrier_generation))throw Failure.Retired;"),
                "check-source" => ("if source.len()>MAX_TEXT{return Err(Failure::PayloadTooLarge)}", "if(typeof signature!=='bigint'||signature<0n||signature>0xffffffffffffffffn)throw Failure.Malformed;if(encoder.encode(source).length>MAX_TEXT)throw Failure.PayloadTooLarge;"),
                "next-correlation" => ("let correlation=self.last_correlation.unwrap_or(0).checked_add(1).expect(\"correlation exhausted; end this session\");self.last_correlation=Some(correlation);", "if(this.lastCorrelation===0xffffffffffffffffn)throw Error('correlation exhausted; end this session');const correlation=this.lastCorrelation=(this.lastCorrelation??0n)+1n;"),
                "insert-entry" => ("self.entries.insert(correlation,Entry{session:self.session,generation,carrier_generation,signature,..Entry::default()});", "this.entries.set(correlation,{session:this.session,generation,carrier_generation,signature,owner:Owner.Active,phase:Phase.Live});"),
                "insert-source" => ("self.sources.insert(correlation,source.into());", "this.sources.set(correlation,source);"),
                "return-correlation" => ("Ok(correlation)", "return correlation;"),
                "set-suspended" => ("self.suspended=suspended;", "this.suspended=suspended;"),
                "owner-transition" => ("let cancelled=self.entries.get_mut(&correlation).is_some_and(|e|e.set_owner(owner));", "const entry=this.entries.get(correlation),cancelled=entry?setOwner(entry,owner):false;"),
                "erase-cancelled" => ("if cancelled {self.spend(correlation);}", "if(cancelled) {this.spend(correlation);}"),
                "return-cancelled" => ("cancelled", "return cancelled;"),
                "erase-call" => ("self.entries.remove(&correlation);self.sources.remove(&correlation);", "this.entries.delete(correlation);this.sources.delete(correlation);"),
                "close-generation" => ("self.generations.remove(&generation);", "this.generations.delete(generation);"),
                "end-generation-calls" => (
                    "let mut ended=Vec::new();self.entries.retain(|correlation,entry|{if entry.carrier_generation != generation {return true;}ended.push(Ended{correlation:*correlation,source:self.sources.remove(correlation).unwrap(),failure});false});ended",
                    "const ended=[];for(const [correlation,entry] of this.entries) if(entry.carrier_generation===generation) {ended.push({correlation,source:this.sources.get(correlation),failure});this.spend(correlation);}return ended;"),
                other => panic!("unknown lifecycle action {other}"),
            };
            rs += &format!("{r}\n");
            js += j;
        }
        rs += "}\n";
        js += "}\n";
    }
    rs += "}";
    (rs, js)
}
/// Adverse schedules expand the declared transitions, owner states and retiring failures.
pub fn cases(t: &toml::Value) -> Vec<serde_json::Value> {
    let mut cases = Vec::new();
    for name in t["transition"].as_table().unwrap().keys() {
        match name.as_str() {
            "retire" => for failure in t["protocol"]["retiring_failures"].as_array().unwrap() {
                for owner in t["enum"]["Owner"].as_array().unwrap() {
                    for suspended in [false,true] {
                        for event in ["Reply","Control"] {
                            let live=matches!(owner.as_str(),Some("Active"|"Paused"));
                            cases.push(serde_json::json!({"operation":"retire","failure":failure.as_str().unwrap(),"owner":owner.as_str().unwrap(),"suspended":suspended,"event":event,"verdict":if event=="Reply"{"Malformed"}else{"Control"},"remaining":if event=="Reply"{if live{2}else{1}}else{0},"ended":if event=="Reply"{0}else if live{2}else{1},"checks":0,"spend":false}));
                        }
                    }
                }
            },
            "owner" => {},
            "issue" => for issued in [false,true] {cases.push(serde_json::json!({"operation":"zero","issued":issued,"verdict":"UnknownCorrelation","spend":false,"remaining":usize::from(issued),"ended":0,"checks":0}));},
            "suspend" => cases.push(serde_json::json!({"operation":"suspend","verdict":"Suspended","spend":false,"remaining":2,"ended":0,"checks":0})),
            "spend" => cases.push(serde_json::json!({"operation":"duplicate","verdict":"Consumed","spend":false,"remaining":1,"ended":0,"checks":1})),
            "start" => cases.push(serde_json::json!({"operation":"restart","verdict":"Retired","spend":false,"remaining":1,"ended":1,"checks":0})),
            "cancel" => for owner in ["Inactive","Gone"] {cases.push(serde_json::json!({"operation":"cancel","owner":owner,"verdict":"Consumed","spend":false,"remaining":1,"ended":0,"checks":0}));},
            other=>panic!("transition {other} needs adverse schedules"),
        }
    }
    cases.push(serde_json::json!({"operation":"throw","verdict":"CommitRefused","spend":true,"remaining":1,"ended":0,"checks":1}));
    for transition in ["retire", "cancel", "spend"] {
        if t["transition"].get(transition).is_some() {
            cases.push(serde_json::json!({"operation":"checker","script_only":true,"action":if transition=="spend"{"duplicate"}else{transition},"verdict":match transition{"retire"=>"Retired","cancel"=>"Consumed",_=>"Accepted"},"spend":transition=="spend","checks":1,"remaining":0,"ended":usize::from(transition=="retire")}));
        }
    }
    cases
}
