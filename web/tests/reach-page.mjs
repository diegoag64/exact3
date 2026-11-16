import vm from 'node:vm';
const cases=JSON.parse(await Bun.stdin.text()),results=[];
for(const {html,boundary,counts} of cases){
  const start=html.indexOf('function listEdge('),end=html.indexOf('function attachEvent(',start);
  if(start<0||end<start)throw Error('emitted list edge helper missing');
  let hits=0,rows=200,offset=1000,last;const frames=[];
  const n={clientHeight:320,clientTop:0,getAttribute:()=>cases.find(c=>c.html===html).margin,
    get children(){return {length:rows}},contains:child=>Number(child.dataset.k.slice(4))<=rows,getBoundingClientRect:()=>({top:0}),addEventListener(_,run){this.scroll=run},
    get lastElementChild(){if(last?.dataset.k!=='row-'+rows)last={dataset:{k:'row-'+rows},getBoundingClientRect:()=>({top:(rows-1)*32-offset,bottom:rows*32-offset})};return last}};
  const context=vm.createContext({r:{isConnected:true,contains:()=>true},requestAnimationFrame:f=>frames.push(f)});
  vm.runInContext(html.slice(start,end),context);
  const attach=()=>{n._eventRun=()=>{hits++;return 'Accepted'};context.listEdge(n,{})};
  const flush=()=>{for(const f of frames.splice(0))f()};attach();flush();const seen=[];
  for(offset of [1000,boundary,boundary+1,boundary+2]){n.scroll();n.scroll();flush();seen.push(hits)}
  rows=220;attach();flush();
  for(offset of [boundary+2,boundary+641,boundary+642]){n.scroll();flush();seen.push(hits)}
  offset=boundary+700;n.scroll();flush();seen.push(hits);
  rows=221;attach();flush();seen.push(hits);
  for(offset of [boundary+701,1000,boundary+700]){n.scroll();flush();seen.push(hits)}
  results.push({seen,expected:counts});
}
console.log(JSON.stringify(results));
