function hostButtonLayout(node,layout){
  if(layout===null)node.removeAttribute('data-exact-layout');
  else if(layout!==undefined&&node.getAttribute('data-exact-layout')!==layout)node.setAttribute('data-exact-layout',layout);
}
const hostBindEditStyle=hostBindStyle;
let hostOfferedLayouts;
hostBindStyle=(node,site,suffix)=>{
  hostBindEditStyle(node,site,suffix);
  hostButtonLayout(node,(hostOfferedLayouts??hostSites)[site]?.button_layout);
};
hostEditLayouts=(styles,before,after)=>{
  const changed=Object.keys(styles).filter(site=>after[site]?.button_layout!==before[site]?.button_layout);
  if(!changed.length)return;
  const selector=changed.map(site=>'[data-site="'+site+'"]').join(',');
  const write=sites=>{
    for(const node of r.querySelectorAll(selector))
      if(hostOwnsStyle(node))hostButtonLayout(node,sites[node.dataset.site]?.button_layout??null);
  };
  return {
    apply(){hostOfferedLayouts=after;write(after);},
    accept(){hostOfferedLayouts=undefined;},
    restore(){hostOfferedLayouts=undefined;write(before);},
  };
};
