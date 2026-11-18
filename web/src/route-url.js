function urlRefuse(reason,detail,fix){throw {reason,detail,fix};}
function urlDecode(text){
  if(/%(?![0-9a-fA-F]{2})/.test(text))urlRefuse('Escape','percent escape','write two hexadecimal digits after every percent sign');
  if(/[^\x21-\x7e]/.test(text))urlRefuse('Syntax','raw URL byte','percent-encode spaces, controls and non-ASCII text');
  try{return decodeURIComponent(text);}catch{urlRefuse('Utf8','escaped bytes','encode valid UTF-8 text');}
}
const urlEncode=text=>encodeURIComponent(text).replace(/[!'()*]/g,c=>'%'+c.charCodeAt(0).toString(16).toUpperCase());
const routePathname=(row/*captures{*/,params/*}else{*//*}captures*/)=>'/'+(row.spell||row.parts)/*captures{*/.map(p=>params&&p.startsWith(':')?urlEncode(params[p.slice(1)]):p)/*}else{*//*}captures*/.join('/');
/*captures{*/function routeParams(row,read){
  const params=Object.fromEntries(paramNames.map(n=>[n,'']));
  row.parts.forEach((p,i)=>{if(p.startsWith(':')){const name=p.slice(1);params[name]=read(name,i);}});
  return params;
}/*}else{*//*}captures*/
function routeURL(raw,external=false){
  if(raw.includes('#'))urlRefuse('Syntax','fragment','this trial accepts path and typed query only');
  const q=raw.indexOf('?'),path=q<0?raw:raw.slice(0,q),query=q<0?'':raw.slice(q+1),values=new Map();
  for(const pair of query?query.split('&'):[]){
    const equal=pair.indexOf('='),name=equal<0?pair:pair.slice(0,equal);let key;
    let keyError;try{key=urlDecode(name);}catch(error){if(external)continue;keyError=error;}
    if(external&&(!key||!key.startsWith('_')&&!queryNames.includes(key)))continue;
    if(equal<0)urlRefuse('Syntax',pair,'write each query parameter as name=value');
    if(keyError)throw keyError;const value=urlDecode(pair.slice(equal+1));
    if(values.has(key))urlRefuse('Duplicate',key,'supply each parameter exactly once');values.set(key,value);
  }
  const originalValues=new Map(values),context=values.get('_context'),outlets=[...values].filter(([k])=>k.startsWith('_outlet.'));values.delete('_context');
  for(const [name]of outlets){if(!/^[A-Za-z_$][A-Za-z0-9_$]*$/.test(name.slice(8)))urlRefuse('Syntax',name,'use a declared outlet name');values.delete(name);}
  if(!path.startsWith('/')||path.startsWith('//')||/[?#\\]/.test(path))urlRefuse('Syntax','path','use an origin-relative path without a fragment or backslash');
  const segments=path==='/'?[]:path.slice(1).split('/').map(urlDecode);
  let row=routeRows.find(r=>!r.notfound&&r.parts.length===segments.length&&r.parts.every((p,i)=>p.startsWith(':')?!!segments[i]:p===segments[i]));
  const unmatched=!row;if(unmatched)row=routeRows.find(r=>r.notfound);
  if(!row)urlRefuse('UnknownRoute',path,'open a URL the app declares');
  if(unmatched){values.clear();for(const [k,v]of originalValues)values.set(k,v);}
  /*captures{*/const params=routeParams(row,(name,i)=>{if(values.has(name))urlRefuse('Duplicate',name,'put a path parameter only in the path');values.set(name,segments[i]);return segments[i];});/*}else{*/const params={};/*}captures*/
  for(const [name,value]of [...values].sort(([a],[b])=>a<b?-1:a>b?1:0)){
    if(!queryNames.includes(name)/*captures{*/&&!row.parts.includes(':'+name)/*}else{*//*}captures*/)urlRefuse('UnknownParameter',name,'use a parameter declared on this destination');
  }
  /*captures{*/for(const [name,value]of [...values].sort(([a],[b])=>a<b?-1:a>b?1:0)){
    if(row.parts.includes(':'+name)&&(!value||value==='.'||value==='..'||/[\/\\]/.test(value)))urlRefuse('Type',name,'use a non-empty, non-dot path segment without separators');
  }/*}else{*//*}captures*/
  if(context!==undefined){const child=routeURL(context);urlRefuse('Placement',child.row.name,'choose a context allowed by the destination');}
  for(const [name,value]of outlets){routeURL(value);urlRefuse('Placement',name.slice(8),'declare this outlet on its owning destination');}
  const suffix=[...values]/*captures{*/.filter(([n])=>!row.parts.includes(':'+n))/*}else{*//*}captures*/.sort(([a],[b])=>a<b?-1:a>b?1:0).map(([n,v])=>urlEncode(n)+'='+urlEncode(v)).join('&');
  return {row,params,url:(unmatched?new URL('https://exact.invalid/'+segments.map(urlEncode).join('/')).pathname:routePathname(row,params))+(suffix?'?'+suffix:'')};
}
