import { tool } from '../../tools/browser/paths.mjs';
import {test,expect} from 'bun:test';
import {resolve} from 'node:path';
import {root,out} from './compiler.mjs';
import {conforms} from '../../host/web-js/shape.js';

test('the copied JavaScript shape boundary accepts a pair and refuses lone surrogates',()=>{
  expect(conforms('😀','s')).toBe(true);
  expect(conforms('\uD800','s')).toBe(false);
  expect(conforms('\uDC00','s')).toBe(false);
});
test('native transport refuses a lone surrogate before calling the rule',()=>{
  const input=JSON.stringify({fn:'text_len',args:['\uD800']})+'\n';
  const process=Bun.spawnSync([tool(root, 'single-source-trial', ['-p','single-source-trial','--bin','single-source-trial']),'B'],{stdin:new TextEncoder().encode(input),stdout:'pipe',stderr:'pipe'});
  expect(process.exitCode).not.toBe(0);
  expect(new TextDecoder().decode(process.stdout)).toBe('');
  expect(new TextDecoder().decode(process.stderr)).toContain('valid JSON input required');
});
test('two generated resource states remain independent without mutating caller values',async()=>{
  const {resource}=await import(resolve(out,'A/all.js'));
  const first=Object.freeze([0,null,false]);
  const second=Object.freeze([1,Object.freeze([0]),false]);
  const nextFirst=resource(first,true,[1],false,7);
  const nextSecond=resource(second,true,[2],false,8);
  expect(nextFirst).toEqual([7,[1],false]);
  expect(nextSecond).toEqual([8,[2],false]);
  expect(resource(nextFirst,false,[2],true,9)).toEqual([7,null,true]);
  expect(nextSecond).toEqual([8,[2],false]);
  expect(first).toEqual([0,null,false]);expect(second).toEqual([1,[0],false]);
});
