import {readFileSync} from 'node:fs';

const rules=JSON.parse(readFileSync(new URL('../../../src/control/admission.json',import.meta.url)));
const text=['text',true],box=['checkbox',true];
const save=[['save']],typed=[['type',0,'z'],...save];
const pair=[['check',0],['check',1],...save];
// Each row of the table has a drawing: a page just inside an admitted class, or a page
// that fails that one clause and no earlier one. The second and later entries of a clause
// are the other ways to fail it.
const samples={
  'indirect-binding [indirect]':[
    [[box],{bindings:['(!v0)']},[['check',0],...save]],
    [[text],{bindings:['(v0 + "")']},typed],
    [[text],{owned:0,reads:[]},typed],
  ],
  'repeated-control [repeated]':[
    [[box],{repeat:0},[['check',0],...save]],
    // Two repetitions of one control are two fields on one slot.
    [[box,box],{twins:true,reads:[0]},[['check',0],['check',1],['check',0],...save]],
  ],
  'shared-slot [shared]':[
    ...[false,true].flatMap(reader=>[{}, {save:['    v0 = false']}].map(writes=>
      [[box,['checkbox',reader]],{bindings:[0,0],reads:[0],writes},pair])),
    [[box,['checkbox',false]],{bindings:[0,0],reads:[0,1]},pair],
    [[['checkbox',false],['checkbox',false]],{bindings:[0,0],reads:[1]},pair],
    [[box,box],{bindings:[0,0],reads:[0]},[['check',0],['check',1],['check',0],...save]],
    // The other route's arm holds the second control: the document is one page.
    [[box],{large:true,away:['input type="checkbox" checked=v0 change=edit0 aria-label="Again"']},[['check',0],...save]],
  ],
  'foreign-writer [foreign]':[
    [[text],{writes:{save:['    v0 = ""']}},[...save,['type',0,'z']]],
    [[text,box],{writes:{edit1:['    v0 = ""']}},[['type',0,'z'],['check',1],...save]],
    [[text],{actions:['clear','save'],derive:0},[['type',0,'z'],['clear'],['save']]],
    [[text],{actions:['submit'],writes:{submit:['    v0 = ""']}},[['type',0,'z'],['enter']]],
  ],
  'reader-form [reader]':[
    [[text],{readers:{0:['    if v == "a"','      v0 = v']}},typed],
    [[text],{state:['  state zero = 0'],readers:{0:['    v0 = v','    calls = `${1 / zero}`']}},typed],
    [[text],{readers:{0:['    v0 = v','    calls = calls + "e"']}},typed],
    [[['checkbox',false]],{},save],
    ...['v.trim()','v.toUpperCase()'].flatMap(normal=>[false,true].map(enter=>[
      [text],{normalizes:{0:normal},actions:['save','submit']},
      [['silent',0,' z '],[enter?'enter':'save']]
    ])),
  ],
  // The schedule that loses the draft: type before activation, leave after it, return to
  // the kept entry, and press, which blurs the field. The fourth entry places the acts and
  // the fifth is the reading a publisher that admitted the page must give.
  'change-only-text [change-only]':[
    [[['text','change']],{},[['type',0,'xy'],...save],{back:'retained',arrive:1,split:1,resume:1},
      [{law:'L2',expected:['0=xy'],actual:[]},{law:'L3 control',expected:['xy'],actual:['a']}]],
  ],
  'dependent-attribute [dependent-attribute]':[
    [[box,box],{attrs:{1:'disabled=v0'}},pair],
    [[box,box],{attrs:{1:'inert=v0'}},pair],
  ],
  'dependent-children [dependent-children]':[
    [[box,['select',true]],{options:{1:'!v0'}},[['check',0],['pointer',1,2],...save]],
  ],
  'dependent-presence [dependent-presence]':[[[box,box],{when:{1:'!v0'}},pair]],
  'dependent-ancestor [dependent-ancestor]':[[[box,box],{around:{1:'inert=v0'}},pair]],
  'gesture-target [other-target]':[[[text],{press:0},[['tap',0],...save]]],
  'gesture-derive [derived]':[
    [[box],{press:0,derive:0},[['tap',0],...save]],
    [[text],{derive:0},typed],
  ],
  'unrecorded-choice [unrecorded]':[[[box],{actions:[]},[['check',0]]]],
  'mixed [choice,text]':[[[text,box],{},typed]],
  'editors [text]':[[[text],{},typed]],
  'choices [choice]':[
    [[box],{},[['check',0],...save]],
    [[box],{press:0},[['tap',0],...save]],
    [[['select',true]],{press:0},[['pointer',0,1],...save]],
    [[['range',true]],{},[['key',0,2],...save]],
    [[['select',true]],{press:0},[['tap',0],...save]],
  ],
  'no-reader []':[[[],{},save]],
};
const inside=new Set(['editors','choices','mixed','no-reader']);
export function admissionCases(table=rules){
  const remaining=new Set(Object.keys(samples));
  const jobs=table.flatMap(({class:classification,when,awaited})=>{
    const witness=classification+' ['+[...when].sort().join(',')+']';
    if(!remaining.delete(witness))throw Error('Missing or repeated draw for '+witness);
    if(!!awaited===inside.has(classification))throw Error('Wrong admission for '+witness);
    return samples[witness].flatMap(([controls,extra,acts,row,breaks],index)=>
      (extra.press!==undefined||extra.normalizes?[acts.length,0]:[acts.length]).map(arrive=>({
      id:classification+'/'+index+(arrive?'':'/active'),classification,awaited:!!awaited,
      shape:{controls,actions:['save'],...extra},...(breaks?{breaks}:{}),
      r:{shape:classification+'/'+index,mode:'release',engine:'chromium',back:'load',acts,arrive,
        split:acts.length,restore:'native',wake:'show',image:false,tail:false,...row}
    })));
  });
  if(remaining.size)throw Error('Undrawn boundary '+[...remaining].join('; '));
  return jobs;
}

// Keep the seam observable when an admitted class, clause or boundary changes.
export function checkCoverage(){
  for(const [table,message] of [
    [[...rules,{class:'editors',when:['another shape']}],'Missing or repeated draw'],
    [rules.filter(row=>row.class!=='shared-slot'),'Undrawn boundary'],
    [rules.map(row=>row.class==='shared-slot'?{...row,awaited:false}:row),'Wrong admission'],
  ]){
    let failure;
    try{admissionCases(table);}catch(error){failure=error.message;}
    if(!failure?.startsWith(message))throw Error('The admission coverage change escaped: '+message);
  }
}
