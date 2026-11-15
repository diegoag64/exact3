import { test, expect } from 'bun:test';
import { Parser, validate, readForm, reachable, entries, printFunctions } from './compiler.mjs';
import { mutableState } from './measure.mjs';

test('each independently executable source expresses the same closed rules',()=>{
  const rules=form=>readForm(form).map(({name,params,body})=>({name,params,body}));
  expect(rules('B')).toEqual(rules('A'));
  expect(rules('C')).toEqual(rules('A'));
});
test('small plan retains Back and floor without other feature rules',()=>{
  for(const form of ['A','B','C']) {
    const names=reachable(readForm(form),entries.small).map(f=>f.name);
    expect(names).toContain('do_back');expect(names).toContain('numeric');
    expect(names).not.toContain('resource');expect(names).not.toContain('formatting');
    expect(mutableState(printFunctions(reachable(readForm(form),entries.small),'js'))).toEqual([]);
  }
});
test('Rust translator refuses operations outside the pure subset with a fix',()=>{
  expect(()=>new Parser('fn f(x: V) -> V { x[0] }','source.rs').rust()).toThrow('source.rs:1');
  expect(()=>new Parser('fn f(x: V) -> V { x + x }','source.rs').rust()).toThrow('use the documented subset');
});
test('recursive source rules are refused before printing',()=>{
  const fs=new Parser('fn f(x: V) -> V { f(x) }','source.rs').rust();
  expect(()=>validate(fs,'source.rs')).toThrow('use structural fold');
});
test('state census distinguishes immutable functions from shared mutable containers',()=>{
  expect(mutableState('const f=x=>x; const state=[]; let count=0; function step(){count++;state.push(1)}')).toEqual(['count','state']);
  expect(mutableState('const f=Math.floor; function run(x){const local=[];local.push(x);return f(x)}')).toEqual([]);
});
