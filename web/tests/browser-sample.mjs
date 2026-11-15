// Stable samples keep the hostless product exhaustive and bound Chrome work.
export const sampleSeed=0x6c2026;
export function sample(rows, count, seed=sampleSeed) {
  let state=seed>>>0;
  const ranked=rows.map((row,index)=>{state^=state<<13;state^=state>>>17;state^=state<<5;return {row,index,rank:state>>>0};});
  return ranked.sort((a,b)=>a.rank-b.rank||a.index-b.index).slice(0,count).sort((a,b)=>a.index-b.index).map(r=>r.row);
}
