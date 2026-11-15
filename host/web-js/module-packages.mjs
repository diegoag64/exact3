import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
export function moduleInterfaces(app) {
  return modulePackages(app).filter(i=>i.declaration.kind==='interface');
}

function modulePackages(app) {
  const out=new Map(), read=(path)=>{ try { return JSON.parse(readFileSync(path,'utf8')); } catch { return null; } };
  const entry=(exports, key)=>{
    const t=exports && typeof exports==='object' ? (Object.keys(exports).some(k=>k.startsWith('.')) ? exports[key] : key==='.' ? exports : null) : key==='.' ? exports : null;
    return typeof t==='string' ? t : t && typeof t==='object' ? (t.contract ?? t.default ?? null) : null;
  };
  for (let dir=app; ; dir=dirname(dir)) {
    const modules=join(dir,'node_modules');
    if (existsSync(modules)) {
      const names=readdirSync(modules).flatMap(n=>n.startsWith('@') ? (statSync(join(modules,n)).isDirectory() ? readdirSync(join(modules,n)).map(m=>n+'/'+m) : []) : [n]);
      for (const name of names) {
        if (out.has(name)) continue;
        const root=join(modules,name), pkg=read(join(root,'package.json')), main=entry(pkg?.exports,'.');
        if (!pkg || !main || !/(^|\/)exact\.json$/.test(main)) continue;
        const declaration=read(resolve(root,main));
        if (!['interface','implementation'].includes(declaration?.kind)) continue;
        const implementations=Object.keys(pkg.exports).filter(k=>k.startsWith('./')).map(k=>({name:name+k.slice(1),file:entry(pkg.exports,k)}))
          .filter(i=>i.file && /\/exact\.json$/.test(i.file)).map(i=>({name:i.name,dir:dirname(resolve(root,i.file)),json:read(resolve(root,i.file))})).filter(d=>d.json?.kind==='implementation');
        out.set(name,{name,root,declaration,implementations});
      }
    }
    if (dirname(dir)===dir) break;
  }
  return [...out.values()];
}

/** The implementation bound to interface `iface` for `target` (LLP 1133.001
 * D4): the one `app.json` names for the target, else the app's one direct
 * dependency that implements it there, else the one the interface carries;
 * `null` for none. Each choice is checked against the interface's version. */
export function implementationFor(app, iface, target) {
  const read=(path)=>{ try { return JSON.parse(readFileSync(path,'utf8')); } catch { return null; } };
  const located=(name)=>{
    const parts=name.split('/'), take=name.startsWith('@') ? 2 : 1;
    const packageName=parts.slice(0,take).join('/'), subpath=parts.slice(take).join('/');
    const key=subpath ? `./${subpath}` : '.';
    for (let dir=app; ; dir=dirname(dir)) {
      const root=join(dir,'node_modules',packageName), pkg=read(join(root,'package.json'));
      const main=typeof pkg?.exports==='string' && key==='.' ? pkg.exports : pkg?.exports?.[key];
      const at=typeof main==='string' ? main : main?.contract ?? main?.default;
      if (pkg && typeof at==='string' && /(^|\/)exact\.json$/.test(at)) { const json=read(resolve(root,at)); return json && {name,dir:dirname(resolve(root,at)),json}; }
      if (dirname(dir)===dir) return null;
    }
  };
  const covers=(i)=>i?.json?.kind==='implementation' && String(i.json.implements ?? '').replace(/@[^@]*$/,'')===iface.name && (i.json.targets ?? []).includes(target);
  const checked=(i)=>{
    const range=String(i.json.implements).slice(iface.name.length+1), version=read(join(iface.root,'package.json'))?.version;
    if (range && version && !Bun.semver.satisfies(version,range)) throw new Error(`bake-implementation-mismatch: ${i.name ?? iface.name} implements ${i.json.implements}, and the installed ${iface.name} is ${version}`);
    return i;
  };
  const manifest=read(join(app,'app.json')), named=manifest?.implementations?.[iface.name]?.[target];
  if (named) {
    const i=located(named);
    if (!covers(i)) throw new Error(`bake-implementation-missing: app.json names ${named} for ${iface.name} on ${target}, and ${i ? `it does not implement it for ${target}` : 'it is not installed'}`);
    return checked(i);
  }
  const deps=Object.keys(read(join(app,'package.json'))?.dependencies ?? {}).filter(n=>n!==iface.name).map(located).filter(covers);
  if (deps.length>1) throw new Error(`bake-implementation-ambiguous: ${deps.map(d=>d.name).join(' and ')} each implement ${iface.name} for ${target}; name one in app.json: "implementations": { "${iface.name}": { "${target}": "${deps[0].name}" } }`);
  if (deps.length) return checked(deps[0]);
  const carried=iface.implementations.find(i=>(i.json.targets ?? []).includes(target));
  return carried ? checked({name:iface.name,...carried}) : null;
}

export function packageConfig(app, target, { extensions, release = false }) {
  let manifest = {};
  try { manifest = JSON.parse(readFileSync(resolve(app, 'app.json'), 'utf8')); } catch { /* a plain Contract directory */ }
  const out = new Map();
  for (const i of moduleInterfaces(app).filter(i => extensions[i.name.split('/').at(-1)] === i.name)) {
    const declared = i.declaration?.config?.[target];
    if (!declared) continue;
    const given = manifest.packages?.[i.name]?.[target] ?? {}, config = {};
    for (const [key, d] of Object.entries(declared)) {
      let value = given[key];
      if (d.type === 'env' && value !== undefined) value = typeof value?.env === 'string' ? process.env[value.env] : undefined;
      const required = d.required === true || (d.required === 'release' && release);
      if ((value === undefined || value === '') && required) {
        const how = d.type === 'env' ? `{"env": "<VARIABLE>"} naming a variable that is set` : `a ${d.type}`;
        throw new Error(`${d.missing ?? 'bake-config-missing'}: app.json "packages": {"${i.name}": {"${target}": {"${key}": …}}} needs ${how}`);
      }
      if (value !== undefined && value !== '') config[key] = value;
    }
    out.set(i.name.split('/').at(-1), config);
  }
  return out;
}

/** Each extension's web implementation, as bound (LLP 1133.001 D4):
 * extension name to the implementation's JavaScript entry. */
export function webImplementations(app, extensions) {
  const out=new Map();
  for (const iface of moduleInterfaces(app).filter(i => extensions[i.name.split('/').at(-1)] === i.name)) {
    const web=implementationFor(app,iface,'web'), file=web?.json.sources?.javascript?.[0];
    if (file) out.set(iface.name.split('/').at(-1),resolve(web.dir,file));
  }
  return out;
}

