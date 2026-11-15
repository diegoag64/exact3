import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';

export const root = import.meta.dir;
export const out = resolve(root, 'target/generated');
export const entries = {
  router: ['router', 'empty_router'],
  functions: ['numeric', 'text_len', 'collection', 'refusing', 'formatting'],
  resource: ['resource', 'empty_resource'],
  small: ['do_back', 'numeric'],
};
entries.all = [...entries.router, ...entries.functions, ...entries.resource];
const primitives = ['nth','put','len','append','take','indexed','fold','is_arr','eq','ne','lt','le','both','either','neg','add','sub','mul','div','rem','flr','trunc','finite','utf16','cat','decimal','seq'];

export class Parser {
  constructor(text, file) {
    this.text = text; this.file = file; this.i = 0;
    this.tokens = [...text.matchAll(/\s+|\/\/[^\n]*|--[^\n]*|"(?:\\.|[^"\\])*"|[A-Za-z_][A-Za-z_0-9]*|-?\d+(?:\.\d+)?|->|:=|[{}()[\],;:.!=*]/g)]
      .filter(m => !/^\s|^\/\/|^--/.test(m[0])).map(m => ({ t:m[0], p:m.index }));
    const stripped = text.replace(/\s+|\/\/[^\n]*|--[^\n]*|"(?:\\.|[^"\\])*"|[A-Za-z_][A-Za-z_0-9]*|-?\d+(?:\.\d+)?|->|:=|[{}()[\],;:.!=*]/g, '');
    if (stripped) throw Error(`${file}: unsupported tokens ${stripped.slice(0,40)}; use the documented subset`);
  }
  peek(t) { return this.tokens[this.i]?.t === t; }
  take(t) {
    const token = this.tokens[this.i++];
    if (!token || (t && token.t !== t)) this.fail(`expected ${t ?? 'token'}, got ${token?.t ?? 'end'}`);
    return token.t;
  }
  fail(message) {
    const line = this.text.slice(0,this.tokens[this.i-1]?.p ?? this.text.length).split('\n').length;
    throw Error(`${this.file}:${line}: ${message}; rewrite using calls, let and if`);
  }
  rustExpr() {
    if (this.peek('let')) {
      this.take(); const name=this.take(); this.take('='); const value=this.rustExpr(); this.take(';');
      return { let:name, value, body:this.rustExpr() };
    }
    if (this.peek('if')) {
      this.take(); this.take('truth'); this.take('('); const guard=this.rustExpr(); this.take(')');
      this.take('{'); const yes=this.rustExpr(); this.take('}'); this.take('else'); this.take('{'); const no=this.rustExpr(); this.take('}');
      return { if:guard, yes, no };
    }
    const name=this.take();
    if (!this.peek('(')) {
      if (this.peek('.')) { this.take(); this.take('clone'); this.take('('); this.take(')'); }
      return { var:name };
    }
    this.take('(');
    if (name==='n' || name==='s' || name==='b') {
      const raw=this.take(); this.take(')');
      return name==='n' ? {num:Number(raw)} : name==='s' ? {str:JSON.parse(raw)} : {bool:raw==='true'};
    }
    if (name==='a') {
      this.take('vec'); this.take('!'); this.take('['); const xs=[];
      while (!this.peek(']')) { xs.push(this.rustExpr()); if (!this.peek(']')) this.take(','); }
      this.take(']'); this.take(')'); return { arr:xs };
    }
    const args=[];
    while (!this.peek(')')) { args.push(this.rustExpr()); if (!this.peek(')')) this.take(','); }
    this.take(')'); return {call:name,args};
  }
  rust() {
    const fs=[];
    if(this.peek('use')) { while(!this.peek(';')) this.take(); this.take(); }
    while(this.i<this.tokens.length) {
      const start=this.tokens[this.i].p;
      this.take('fn'); const name=this.take(); this.take('('); const params=[];
      while(!this.peek(')')) { params.push(this.take()); this.take(':'); this.take('V'); if(!this.peek(')')) this.take(','); }
      this.take(')'); this.take('->'); this.take('V'); this.take('{'); const body=this.rustExpr(); this.take('}');
      fs.push({name,params,body,line:this.text.slice(0,start).split('\n').length});
    }
    return fs;
  }
  leanExpr() {
    if (!this.peek('(')) return {var:this.take()};
    this.take('('); const op=this.take();
    if(op==='let') { const name=this.take(); this.take(':='); const value=this.leanExpr(); this.take(';'); const body=this.leanExpr(); this.take(')'); return {let:name,value,body}; }
    if(op==='if') { this.take('truth'); const guard=this.leanExpr(); this.take('then'); const yes=this.leanExpr(); this.take('else'); const no=this.leanExpr(); this.take(')'); return {if:guard,yes,no}; }
    if(['n','s','b'].includes(op)) {
      let raw; if(op==='n' && this.peek('(')) {this.take();raw=this.take();this.take(')');} else raw=this.take(); this.take(')');
      return op==='n' ? {num:Number(raw)} : op==='s' ? {str:JSON.parse(raw)} : {bool:raw==='true'};
    }
    if(op==='a') {
      this.take('['); const xs=[];
      while(!this.peek(']')) { xs.push(this.leanExpr()); if(!this.peek(']')) this.take(','); }
      this.take(']'); this.take(')'); return {arr:xs};
    }
    const args=[]; while(!this.peek(')')) args.push(this.leanExpr()); this.take(')'); return {call:op,args};
  }
  lean() {
    const fs=[];
    while(this.i<this.tokens.length) {
      const start=this.tokens[this.i].p;
      this.take('def'); const name=this.take(), params=[];
      while(this.peek('(')) {this.take(); params.push(this.take()); this.take(':'); this.take('V'); this.take(')');}
      this.take(':'); this.take('V'); this.take(':='); const body=this.leanExpr();
      fs.push({name,params,body,line:this.text.slice(0,start).split('\n').length});
    }
    return fs;
  }
}
function walk(e, visit) {
  visit(e);
  if(e.let) {walk(e.value,visit);walk(e.body,visit);}
  if(e.if) {walk(e.if,visit);walk(e.yes,visit);walk(e.no,visit);}
  if(e.args) e.args.forEach(x=>walk(x,visit));
  if(e.arr) e.arr.forEach(x=>walk(x,visit));
}
export function validate(fs, file) {
  const names=new Set(fs.map(f=>f.name));
  if(names.size!==fs.length) throw Error(`${file}: duplicate rule name; name each rule once`);
  for(const f of fs) {
    walk(f.body, e=>{
      if(e.call && !names.has(e.call) && !primitives.includes(e.call) && e.call!=='nil') throw Error(`${file}:${f.line}: unknown operation ${e.call}; add an explicit substrate definition`);
    });
    const known=new Set(f.params);
    function scope(e,vars) {
      if(e.var && !vars.has(e.var) && !names.has(e.var)) throw Error(`${file}:${f.line}: unknown value ${e.var}; bind it before use`);
      if(e.let) {scope(e.value,vars);scope(e.body,new Set([...vars,e.let]));}
      if(e.if) {scope(e.if,vars);scope(e.yes,vars);scope(e.no,vars);}
      (e.args??e.arr??[]).forEach(x=>scope(x,vars));
    }
    scope(f.body,known);
  }
  const finished=new Set(), visiting=new Set();
  function acyclic(name) {
    if(visiting.has(name))throw Error(`${file}: recursive rule ${name}; use structural fold`);
    if(finished.has(name))return;visiting.add(name);
    walk(fs.find(f=>f.name===name).body,e=>{if(names.has(e.call))acyclic(e.call);if(names.has(e.var))acyclic(e.var);});
    visiting.delete(name);finished.add(name);
  }
  fs.forEach(f=>acyclic(f.name));
  return fs;
}
function readTable(text) {
  const table=JSON.parse(text), cache=new Map();
  const firstRow=text.slice(0,text.indexOf('"rows":[')).split('\n').length+1;
  function node(id) {
    if(cache.has(id))return cache.get(id);
    const row=table.rows[id];
    if(!Array.isArray(row))throw Error(`sources/table.json:${firstRow+id}: missing expression row; fix its reference`);
    const [kind,...values]=row;
    const child=i=>{if(!Number.isInteger(i)||i<0||i>=id)throw Error(`sources/table.json:${firstRow+id}: rows must refer to earlier rows`);return node(i);};
    let e;
    if(['num','str','bool','var'].includes(kind))e={[kind]:values[0]};
    else if(kind==='arr')e={arr:values.map(child)};
    else if(kind==='let')e={let:values[0],value:child(values[1]),body:child(values[2])};
    else if(kind==='if')e={if:child(values[0]),yes:child(values[1]),no:child(values[2])};
    else if(kind==='call')e={call:values[0],args:values.slice(1).map(child)};
    else throw Error(`sources/table.json:${firstRow+id}: unknown row kind ${kind}; use a closed expression`);
    cache.set(id,e);return e;
  }
  return table.functions.map(f=>({...f,body:node(f.row),line:firstRow+f.row}));
}
export function readForm(form, sourceText) {
  const path=`sources/${form==='A'?'table.json':form==='B'?'rules.rs':'rules.lean'}`;
  const text=sourceText??readFileSync(resolve(root,path),'utf8');
  const fs=form==='A'?readTable(text):form==='B'?new Parser(text,path).rust():new Parser(text,path).lean();
  return validate(fs,path).map(f=>({...f,origin:`${path}:${f.line}`}));
}
export function expr(e,target,names) {
  if('num' in e) return target==='js'?String(e.num):target==='rs'?`n(${e.num}.0)`:`(n (${e.num}))`;
  if('str' in e) return target==='js'?JSON.stringify(e.str):target==='rs'?`s(${JSON.stringify(e.str)})`:`(s ${JSON.stringify(e.str)})`;
  if('bool' in e) return target==='js'?String(e.bool):target==='rs'?`b(${e.bool})`:`(b ${e.bool})`;
  if(e.var) return target==='rs' && !names.has(e.var)?`${e.var}.clone()`:e.var;
  if(e.arr) { const xs=e.arr.map(x=>expr(x,target,names)).join(', '); return target==='js'?`[${xs}]`:target==='rs'?`a(vec![${xs}])`:`(a [${xs}])`; }
  if(e.let) {
    const value=expr(e.value,target,names), body=expr(e.body,target,names);
    return target==='js'?`((${e.let})=>${body})(${value})`:target==='rs'?`{let ${e.let}=${value};${body}}`:`(let ${e.let} := ${value}; ${body})`;
  }
  if(e.if) {
    const cond=expr(e.if,target,names), yes=expr(e.yes,target,names), no=expr(e.no,target,names);
    return target==='js'?`(${cond}?${yes}:${no})`:target==='rs'?`if truth(${cond}) {${yes}} else {${no}}`:`(if truth ${cond} then ${yes} else ${no})`;
  }
  const args=e.args.map(x=>expr(x,target,names));
  if(target==='js' && e.call==='nil') return 'null';
  return target==='lean'?`(${e.call}${args.length?' '+args.join(' '):''})`:`${e.call}(${args.join(', ')})`;
}
export function printFunctions(fs,target) {
  const names=new Set(fs.map(f=>f.name));
  return fs.map(f=>{
    const body=expr(f.body,target,names);
    if(target==='rs') return `// ${f.origin??'source row '+f.name}\nfn ${f.name}(${f.params.map(p=>p+': V').join(', ')}) -> V { ${body} }`;
    if(target==='lean') return `-- ${f.origin??'source row '+f.name}\ndef ${f.name} ${f.params.map(p=>`(${p} : V)`).join(' ')} : V := ${body}`;
    return `// ${f.origin??'source row '+f.name}\nfunction ${f.name}(${f.params.join(',')}) {return ${body}}`;
  }).join('\n');
}
export function reachable(fs,roots) {
  const names=new Set(fs.map(f=>f.name)), seen=new Set();
  function add(name) {
    if(seen.has(name)) return; const f=fs.find(f=>f.name===name);
    if(!f) throw Error(`missing rule ${name}; fix the plan closure`); seen.add(name);
    walk(f.body,e=>{if(names.has(e.call)) add(e.call); if(names.has(e.var)) add(e.var);});
  }
  roots.forEach(add); return fs.filter(f=>seen.has(f.name));
}
export function generate(form, directory=out, sourceText) {
  const fs=readForm(form,sourceText), dir=resolve(directory,form); mkdirSync(dir,{recursive:true});
  writeFileSync(resolve(dir,'rules.rs'),form==='B'?(sourceText??readFileSync(resolve(root,'sources/rules.rs'),'utf8')):printFunctions(fs,'rs'));
  writeFileSync(resolve(dir,'Rules.lean'),`import Support\nnamespace Trial\n${form==='C'?(sourceText??readFileSync(resolve(root,'sources/rules.lean'),'utf8')):printFunctions(fs,'lean')}\nend Trial\n`);
  writeFileSync(resolve(dir,'origins.json'),JSON.stringify(Object.fromEntries(fs.map(f=>[f.name,f.origin])),null,2)+'\n');
  for(const [piece,roots] of Object.entries(entries)) {
    const selected=reachable(fs,roots), used=new Set();
    selected.forEach(f=>walk(f.body,e=>{if(primitives.includes(e.call)) used.add(e.call);}));
    const js=`import {${[...used].join(',')}} from ${JSON.stringify(resolve(root,'support/value.js'))};\n${printFunctions(selected,'js')}\nexport {${roots.join(',')}};\n`;
    writeFileSync(resolve(dir,`${piece}.js`),js);
  }
  return fs;
}
if(import.meta.main) {
  for(const f of ['A','B','C']) generate(f);
}
