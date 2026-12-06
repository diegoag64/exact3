//! Imperative `openWindow` runtime helper and `window=` policy table for Web (`LLP 1212.000` D3).
//!
//! Emitted ONLY when the compiled plan invokes `openWindow(...)` (`P9`: zero bytes otherwise).
//! Uses FNV-1a 64-bit hashed `exact_<16-hex>` `window.name` tokens so entity URLs/PII never
//! leak into cross-origin-observable `window.name`.

use crate::plan::Plan;
use serde_json::json;

/// Returns `true` when the plan reaches an `openWindow(...)` command.
pub(crate) fn enabled(plan: &Plan) -> bool {
    plan.router.is_some() && crate::commands::selected(plan).open_window
}

/// Emits the `routeOpenWindow(raw, reuseOpt)` helper and sparse policy/identity tables.
pub(crate) fn runtime(plan: &Plan) -> String {
    if !enabled(plan) {
        return String::new();
    }
    let mut policies = serde_json::Map::new();
    for w in &plan.route_windows {
        if let Some(row) = plan.routes.get(w.route.0 as usize) {
            policies.insert(plan.str(row.name).to_owned(), json!(w.policy));
        }
    }
    let mut id_queries: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
    for rp in &plan.route_params {
        if rp.is_query && rp.identity {
            if let Some(row) = plan.routes.get(rp.route.0 as usize) {
                let entry = id_queries
                    .entry(plan.str(row.name).to_owned())
                    .or_insert_with(|| json!([]));
                if let Some(arr) = entry.as_array_mut() {
                    arr.push(json!([plan.str(rp.name), plan.str(rp.default_value)]));
                }
            }
        }
    }
    format!(
        "const routeWinPolicies={policies},routeWinIdQ={id_q},routeWins=new Map();\
function routeWinHash(s){{let h=0xcbf29ce484222325n;for(let i=0;i<s.length;i++){{h^=BigInt(s.charCodeAt(i));h=(h*0x100000001b3n)&0xffffffffffffffffn;}}return 'exact_'+h.toString(16).padStart(16,'0');}}\
function routeWinKey(d,p){{if(p===2)return 'exact:route:'+d.row.name;const [path,qs='']=d.url.split('#',1)[0].split('?'),defs=routeWinIdQ[d.row.name];let q='';if(defs&&qs){{const sp=new URLSearchParams(qs),kept=[];for(const [k,def]of defs){{const v=sp.get(k);if(v!==null&&v!==def)kept.push(encodeURIComponent(k)+'='+encodeURIComponent(v));}}if(kept.length)q='?'+kept.sort().join('&');}}return 'exact:entity:'+d.row.name+':'+path+q;}}\
const routeWinBc=(()=>{{try{{const c=new BroadcastChannel('exact:win:'+scopeKey);c.unref?.();c.onmessage=e=>{{if(e.data?.type==='focus'&&e.data.key&&window.name===e.data.key)try{{window.focus();}}catch{{}}}};return c;}}catch{{return null;}}}})();\
function routeOpenWindow(raw,reuseOpt){{const d=routeURL(String(raw),true),pol=routeWinPolicies[d.row.name]||0,reuse=typeof reuseOpt==='boolean'?reuseOpt:(pol===1||pol===2);if(!reuse){{try{{window.open(d.url,'_blank','noopener');}}catch{{}}return;}}const name=routeWinHash(routeWinKey(d,pol));const held=routeWins.get(name);if(held&&!held.closed){{try{{held.focus();if(held.location.pathname+held.location.search!==d.url)held.location.assign(d.url);}}catch{{}}try{{routeWinBc?.postMessage({{type:'focus',key:name}});}}catch{{}}return;}}try{{const w=window.open(d.url,name);if(w){{routeWins.set(name,w);try{{w.focus();}}catch{{}}}}}}catch{{}}try{{routeWinBc?.postMessage({{type:'focus',key:name}});}}catch{{}}}}",
        policies = serde_json::Value::Object(policies),
        id_q = serde_json::Value::Object(id_queries),
    )
}
