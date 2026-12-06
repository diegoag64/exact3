//! Embedded Web history modes (`"document"`, `"memory"`, `"hash"`), ShadowRoot root
//! scoping, and `AbortController` teardown (`LLP 1212.000` D5).
//!
//! Zero bytes emitted for default standalone `"document"` publications (`P9`).

/// Browser history adapter selected for a mounted Exact3 Web root (`LLP 1212.000` D5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistoryMode {
    /// Default standalone document: uses `window.navigation` / `window.history`.
    #[default]
    Document,
    /// Isolated in-memory stack (multi-instance / ShadowRoot / micro-frontend):
    /// never touches `window.history`, `location`, `globalThis.navigation`, or host `window.scrollTo`.
    Memory,
    /// Hash-backed history (`location.hash`): isolates path routing from host page paths.
    Hash,
}

/// Emits the closure-local history adapter and `AbortController` teardown for non-`Document`
/// embedded mounts (`LLP 1212.000` D5).
pub fn embed_adapter(mode: HistoryMode, initial_url: &str) -> String {
    let initial = serde_json::to_string(initial_url).unwrap_or_else(|_| "\"/\"".into());
    match mode {
        HistoryMode::Document => String::new(),
        HistoryMode::Memory => format!(
            "const routeEmbedAc=new AbortController(),routeEmbedRoot=()=>r.getRootNode();\
const routeMemEntries=[{{key:'m0',index:0,url:{initial},state:null,getState(){{return this.state;}}}}];\
let routeMemIdx=0;\
const routeMemListeners=new Map();\
const routeNavApi={{get currentEntry(){{return routeMemEntries[routeMemIdx];}},entries(){{return routeMemEntries.slice();}},\
updateCurrentEntry(o){{routeMemEntries[routeMemIdx].state=o?.state??null;}},\
addEventListener(t,f){{if(!routeMemListeners.has(t))routeMemListeners.set(t,new Set());routeMemListeners.get(t).add(f);}},\
removeEventListener(t,f){{routeMemListeners.get(t)?.delete(f);}},\
traverseTo(k){{const i=routeMemEntries.findIndex(e=>e.key===k);if(i<0)return;const from=routeMemEntries[routeMemIdx];routeMemIdx=i;for(const f of routeMemListeners.get('currententrychange')||[])f({{navigationType:'traverse',from}});return{{committed:Promise.resolve(routeMemEntries[i]),finished:Promise.resolve(routeMemEntries[i])}};}}}};\
const routeEmbedAddress=()=>routeMemEntries[routeMemIdx].url;\
function routeEmbedStamp(url,push){{if(push){{routeMemEntries.splice(routeMemIdx+1);const k='m'+routeMemEntries.length;routeMemEntries.push({{key:k,index:routeMemEntries.length,url,state:null,getState(){{return this.state;}}}});routeMemIdx=routeMemEntries.length-1;}}else{{routeMemEntries[routeMemIdx].url=url;}}}}\
r.exactDestroy=()=>{{routeEmbedAc.abort();routeMemListeners.clear();}};"
        ),
        HistoryMode::Hash => format!(
            "const routeEmbedAc=new AbortController(),routeEmbedRoot=()=>r.getRootNode();\
const routeHashRead=()=>{{const h=location.hash.slice(1);return h.startsWith('/')?h:{initial};}};\
const routeNavApi={{currentEntry:{{key:'h0',index:0,getState:()=>history.state}},entries(){{return[this.currentEntry];}},\
updateCurrentEntry(o){{try{{history.replaceState(o?.state??null,'');}}catch{{}}}},\
addEventListener(t,f){{if(t==='currententrychange')addEventListener('hashchange',()=>f({{navigationType:'traverse'}}),{{signal:routeEmbedAc.signal}});}},\
removeEventListener(){{}},traverseTo(){{}}}};\
const routeEmbedAddress=routeHashRead;\
function routeEmbedStamp(url,push){{const target='#'+url;if(location.hash!==target){{if(push)location.hash=url;else history.replaceState(history.state,'',target);}}}}\
r.exactDestroy=()=>{{routeEmbedAc.abort();}};"
        ),
    }
}

/// Adapts stylesheet root/viewport media rules for ShadowRoot container-scoped embeds (`LLP 1212.000` D5).
pub fn shadow_css(css: &str) -> String {
    let scoped = css
        .replace(":root", ":host")
        .replace("@media (min-width:", "@container (min-width:");
    format!(":host{{container-type:inline-size;display:block}}{scoped}")
}
