import {test, expect} from 'bun:test';
import {readFileSync} from 'node:fs';
import {validate} from '../../tools/browser/app.mjs';

const schema=JSON.parse(readFileSync(new URL('../../tools/browser/app.schema.json',import.meta.url),'utf8'));
test('manifest schema accepts content pins and refuses seeded malformed pins',()=>{
  const base={name:'Hello',app:{id:'com.exact.hello',name:'Hello'}};
  expect(validate(base,schema,'',schema)).toEqual([]);
  for(const digit of '0123456789abcdef'){
    expect(validate({...base,toolchain:'sha256:'+digit.repeat(64)},schema,'',schema)).toEqual([]);
  }
  for(const toolchain of [null,3,{},'sha256:short','sha256:'+'A'.repeat(64),'sha256:'+'0'.repeat(65),'0'.repeat(64)]){
    expect(validate({...base,toolchain},schema,'',schema).some(x=>x.includes('toolchain'))).toBe(true);
  }
});

test('a pin and its accepted head pass the same manifest validation as a legacy pin',()=>{
  const base={name:'Hello',app:{id:'com.exact.hello',name:'Hello'},toolchain:'sha256:'+'a'.repeat(64)};
  const head_sha256='b'.repeat(64);
  expect(validate({...base,toolchainRelease:{sequence:2,head_sha256}},schema,'',schema)).toEqual([]);
  for(const toolchainRelease of [{sequence:0,head_sha256},{sequence:2,head_sha256:'bad'},{sequence:2},null]){
    expect(validate({...base,toolchainRelease},schema,'',schema).some(x=>x.includes('toolchainRelease'))).toBe(true);
  }
});
