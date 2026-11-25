    if(!tuple)continue;
    const scheme=getComputedStyle(node).colorScheme, dark=scheme==='dark'||(scheme!=='light'&&matchMedia('(prefers-color-scheme: dark)').matches);
    const selected=hostSites.at(-1)?.modes?.[row.origin.name]?.[tuple]?.[+dark];
    if(!selected)continue;
    const {candidates,winner,links}=selected;
    if(JSON.stringify(candidates[winner])!==JSON.stringify(links[0]))throw Error('Losing declaration claimed as token winner; rebuild development sites');
    row.origin.links=links;
    row.selection={candidates,winner,inputs:tuple.split(' ').map(word=>{const [axis,value]=word.split('=');return {kind:'mode',axis,value};})};
  }
  return trace;
};
