// Retained mutations of the emitted request and status paths.
export const seeds=[
  ['key order',"const requestFor=(source,args)=>sources[source](args);","const requestFor=(source,args)=>{const r=sources[source](args);if(source===1){const a=r.body.indexOf(',\"payload\":'),z=r.body.lastIndexOf(',\"zeta\":');r.body='{'+r.body.slice(z+1,-1)+','+r.body.slice(a+1,z)+','+r.body.slice(1,a)+'}'}return r};"],
  ['none omitted',"const requestFor=(source,args)=>sources[source](args);","const requestFor=(source,args)=>{const r=sources[source](args);if(source===1)r.body=r.body.replace('\\\"absent\\\":null,','');return r};"],
  ['header dropped',"const requestFor=(source,args)=>sources[source](args);","const requestFor=(source,args)=>{const r=sources[source](args);if(source===1)r.headers=r.headers.filter(([n])=>n!=='X-Schema');return r};"],
  ['pointer short','parsed:$pointer(parsed,sourcePointers[entry.source])','parsed:$pointer(parsed,sourcePointers[entry.source].slice(0,-7))'],
  ['integer spelling',"const requestFor=(source,args)=>sources[source](args);","const requestFor=(source,args)=>{const r=sources[source](args);if(source===1)r.body=r.body.replace(':1,',':1.0,');return r};"],
  ['large integer spelling',"const requestFor=(source,args)=>sources[source](args);","const requestFor=(source,args)=>{const r=sources[source](args);if(source===1)r.body=r.body.replace('1000000000000000100','1.0000000000000001e+18');return r};"],
  ['previous pending value','return derived(0,k,[mutations[0].pending],()=>mutations[0].pending);','return false;'],
  ['record initial value','let s0=[\"nested\",','let s0=[\"wrong\",'],
];
export function seed(html,from,to){if(html.split(from).length!==2)throw Error('seed hook must match exactly once: '+from);return html.replace(from,to);}

