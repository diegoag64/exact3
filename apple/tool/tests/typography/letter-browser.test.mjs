import {test, expect} from 'bun:test';
import {readFileSync, writeFileSync} from 'node:fs';
import {cdpBrowser} from '../../../../tools/browser/launch.mjs';
const profile=JSON.parse(readFileSync(new URL('./letter-oracle.json',import.meta.url)));
function failures(rows) {
  const errors=[];
  if(rows.length!==profile.cases.length*3)errors.push('every browser input must be measured');
  for(const r of rows)if(Math.abs(r.delta-r.units*r.spacing)>1/64)errors.push(`${r.text}: ${r.spacing} gives ${r.delta}, expected ${r.units*r.spacing}`);
  return errors;
}
test('letter spacing preserves the measured browser trailing advance and refuses a dropped-spacing seed',async()=>{
  const browser=await cdpBrowser();
  try {
    async function read(drop=false) {
      const {targetId,sessionId}=await browser.page();
      try {
        const r=await browser.cdp.send('Runtime.evaluate',{expression:`(()=>{const rows=[];for(const {text,units} of ${JSON.stringify(profile.cases)}) {let base;for(const spacing of [0,2,-1]) {const s=document.createElement('span');s.style.cssText='display:inline-block;font:24px Arial;white-space:pre;letter-spacing:'+(${drop}?0:spacing)+'px';s.textContent=text;document.body.append(s);const width=s.getBoundingClientRect().width;if(spacing===0)base=width;rows.push({text,units,spacing,width,delta:width-base});s.remove();}}return {userAgent:navigator.userAgent,rows};})()`,returnByValue:true},sessionId);
        if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));
        return r.result.value;
      } finally {await browser.cdp.send('Target.closeTarget',{targetId});}
    }
    const observed=await read();expect(failures(observed.rows)).toEqual([]);
    const seeded=await read(true);expect(failures(seeded.rows).length).toBeGreaterThan(0);
    writeFileSync(new URL('../../../../target/letter-spacing-browser.json',import.meta.url),JSON.stringify(observed,null,2));
    console.info(`${observed.userAgent}: ${observed.rows.length} measured widths; dropped spacing refused`);
  } finally {await browser.close();}
},30000);
