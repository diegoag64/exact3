import {readFileSync,writeFileSync,mkdirSync} from 'node:fs';
import {resolve} from 'node:path';
import {root} from './compiler.mjs';
const files=['check','measure','bench','faults'];
const load=(name,dir='target')=>JSON.parse(readFileSync(resolve(root,dir,name+'.json'),'utf8'));
const number=x=>x.toFixed(2);
const spread=x=>`${number(x.median)} [${number(x.min)}, ${number(x.max)}]`;
export function report(dir='target') {
  const c=load('check',dir),m=load('measure',dir),b=load('bench',dir),f=load('faults',dir),lines=[];
  const add=x=>lines.push(x);
  add('### Agreement and proofs\n');
  add(`Seed: \`${c.seed}\`. ${c.cases} inputs per target; ${c.semanticCases??c.cases} defined cases and ${c.outside?.count??0} explicitly outside the list bound. The defined cases give ${(c.semanticCases??c.cases)*9} generated implementation/oracle comparisons; outside classifications are checked separately and are not semantic agreement. NaNs are canonicalized and signed zero is retained.\n`);
  add('| Form | Rust divergences | Bun divergences | Lean divergences | Lemmas proved |');add('| --- | ---: | ---: | ---: | ---: |');
  for(const form of ['A','B','C'])add(`| ${form} | ${c.forms[form].rust} | ${c.forms[form].javascript} | ${c.forms[form].lean} | 3 |`);
  add(`\nCopied native divergences: **${c.copied.rust}**. Copied JavaScript divergences: **${c.copied.javascript}**. These are executor disagreements with the copied Lean definition, not candidate exemptions.\n`);
  add('| Corpus domain | Inputs |');add('| --- | ---: |');for(const [domain,n]of Object.entries(c.domains))add(`| ${domain} | ${n} |`);
  add('\n| Copied JavaScript finding | Occurrences | Smallest retained witness |');add('| --- | ---: | --- |');
  for(const finding of c.findings) {
    const label=finding.fn==='formatting'?'formatTime remainder':finding.input.domain==='router-id-limit'?'visit ID exhausted':'go on empty router';
    const witness=finding.fn==='formatting'?'epoch 0, offset −minimum subnormal, short':finding.input.domain==='router-id-limit'?'one root, next ID 2^53−1, push /d':'empty router, go /';
    add(`| ${label} | ${finding.count??'see receipt'} | ${witness} |`);
  }
  if(c.wallMs)add(`\nThe comparison, including target builds and the nine proof checks, took **${number(c.wallMs/1000)} s** in this run. This single reading is not a gate p95.\n`);
  add('### Delivered JavaScript\n');
  add('Each cell is raw / minified / brotli-11 bytes. All three candidate rows are byte-identical after the same lowering and bundling. The copied row is an extracted rule fixture with the boundary substitutes described below.\n');
  add('| Form | Router | Five functions | Synchronous resource | All | Back + floor, no resource |');add('| --- | ---: | ---: | ---: | ---: | ---: |');
  for(const form of ['A','B','C','oracle']) {
    const cell=piece=>Object.values(m.bytes[form][piece]).join(' / ');
    add(`| ${form==='oracle'?'Copied fixture':form} | ${['router','functions','resource','all','small'].map(cell).join(' | ')} |`);
  }
  add(`\nAll printed candidate closures have **${m.state.A.all.length} module-level mutable bindings**. The small plan's candidate brotli cost is **${m.bytes.A.small.brotli-m.bytes.oracle.small.brotli} bytes larger** than the copied fixture. Full-fixture savings do not establish a production runtime saving.\n`);
  add('### Authored source and retained translator\n');
  add('Source lines include blank lines. Piece counts include reachable rule definitions; file headers and JSON framing are included only in the physical total. Expression nodes make the different layouts comparable.\n');
  add('| Form | Router lines / nodes | Function lines / nodes | Resource lines / nodes | Small lines / nodes | Physical total lines | Total nodes | Source bytes |');add('| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |');
  for(const form of ['A','B','C']){const x=m.source[form];add(`| ${form} | ${['router','functions','resource','small'].map(p=>x.pieces?`${x.pieces[p].lines} / ${x.pieces[p].expressionNodes}`:'unmeasured').join(' | ')} | ${x.lines} | ${x.expressionNodes} | ${x.bytes} |`);}
  add('\n| Retained common component | Lines |');add('| --- | ---: |');for(const [path,n]of Object.entries(m.generator))add(`| \`${path}\` | ${n} |`);
  add(`| Total shared by every form | ${Object.values(m.generator).reduce((a,b)=>a+b,0)} |`);
  add('\nThe value substrate is three target-specific implementations of primitive operations. Its lines are charged to the translator, rather than hidden in the authored-rule total. Harnesses, adapters, reports and benchmarks are additional trial code, not a proposed M1 generator.\n');
  add('### Warm generation and Rust compilation\n');
  add('Milliseconds, median [minimum, maximum]. Generation has seven samples. Piece generation reads/parses the source and prints the selected three targets in memory; the final column also writes the complete output set.\n');
  add('| Form | Router generation | Function generation | Resource generation | Small generation | Complete generation |');add('| --- | ---: | ---: | ---: | ---: | ---: |');
  for(const form of ['A','B','C'])add(`| ${form} | ${['router','functions','resource','small'].map(p=>spread(m.generation[form].pieces[p])).join(' | ')} | ${spread(m.generation[form])} |`);
  add(`\nThree \`rustc -O --crate-type rlib\` samples per cell. The substrate-only control is **${spread(m.compile.baseline)} ms**. Each cell gives absolute compile time followed by the median difference from that control; the difference is an estimate, not an isolated compiler phase. B compiles its selected Rust definitions as written.\n`);
  add('| Form | Router | Functions | Resource | Small | All |');add('| --- | ---: | ---: | ---: | ---: | ---: |');
  for(const form of ['A','B','C'])add(`| ${form} | ${['router','functions','resource','small','all'].map(p=>`${spread(m.compile[form][p])}; +${number(m.compile[form][p].median-m.compile.baseline.median)}`).join(' | ')} |`);
  add('\n### Microbenchmarks\n');
  add('Nanoseconds per adapted call, median [minimum, maximum] over seven samples. Rust uses release builds and `black_box`; Bun consumes each result in a checksum. Values include the record adapters and value ownership costs. The copied Rust resource measurement reconstructs a runner and is **not a like-for-like transition speed comparison**. Its cost cannot be credited as a generated-core speedup.\n');
  for(const target of ['rust','javascript']) {
    add(`**${target==='rust'?'Rust':'Bun'}**\n`);add('| Rule | A | B | C | Copied fixture |');add('| --- | ---: | ---: | ---: | ---: |');
    for(const fn of Object.keys(b[target].A))add(`| ${fn} | ${['A','B','C','oracle'].map(form=>spread(b[target][form][fn])).join(' | ')} |`);
    add('');
  }
  add('### Injected source failure\n');
  add('The mutation changes Back\'s depth guard from greater than one to greater than zero. Every target must reject the resulting root deletion. Rust assertions and Bun failures use the source map; Lean fails `root_back`, and the harness prefixes the same source diagnostic.\n');
  add('| Form | Changed source | Rust exit | Bun failure | Lean exit |');add('| --- | --- | ---: | ---: | ---: |');
  for(const [form,x]of Object.entries(f))add(`| ${form} | \`${x.source}\` | ${x.rust.status} | ${x.javascript.status} | ${x.lean.status} |`);
  add('\nThe diagnostic is `SS-ROOT-BACK <source>:<line>: Back removed the root; restore the depth > 1 guard`. Full observations and target errors are in `results/faults.json`. The failed-mutant Lean output contains `sorryAx` because elaboration failed; the accepted definitions and nine proved lemmas contain no admitted proof.');
  return lines.join('\n');
}
if(import.meta.main) {
  if(process.argv.includes('--record')) {
    mkdirSync(resolve(root,'results'),{recursive:true});
    for(const file of files){const data=load(file);if(file==='faults')for(const f of Object.values(data))f.rust.diagnostic=f.rust.diagnostic.replace(/thread 'main' \(\d+\)/g,"thread 'main'");writeFileSync(resolve(root,'results',file+'.json'),JSON.stringify(data,null,2)+'\n');}
  }
  const text=report(process.argv.includes('--saved')?'results':'target');
  if(process.argv.includes('--check')) {
    const path=resolve(root,'../../llp/1177.009-the-single-source-trial.research.md');
    const block=readFileSync(path,'utf8').match(/<!-- single-source:begin -->\n\n([\s\S]*?)\n\n<!-- single-source:end -->/)?.[1];
    if(block!==text)throw Error('research tables differ from the receipt; run report.mjs with --write after inspecting the reading');
    console.log('Research tables match the recorded receipt');
  } else if(process.argv.includes('--write')) {
    const path=resolve(root,'../../llp/1177.009-the-single-source-trial.research.md');
    const previous=readFileSync(path,'utf8');
    writeFileSync(path,previous.replace(/<!-- single-source:begin -->[\s\S]*?<!-- single-source:end -->/,'<!-- single-source:begin -->\n\n'+text+'\n\n<!-- single-source:end -->'));
  } else console.log(text);
}
