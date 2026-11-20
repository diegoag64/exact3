function hostButtonLayout(node,layout){
  if(layout===null)node.removeAttribute('data-exact-layout');
  else if(layout!==undefined&&node.getAttribute('data-exact-layout')!==layout)node.setAttribute('data-exact-layout',layout);
}
const hostBindEditStyle=hostBindStyle;
hostBindStyle=(node,site,suffix)=>{
  hostBindEditStyle(node,site,suffix);
  hostButtonLayout(node,hostSites[site]?.button_layout);
};
const hostSetLayoutEdit=r.sessionHost.setTokens;
r.sessionHost.setTokens=function(styles,sites,...rest){
  const layouts=new Map();
  if(Array.isArray(sites))for(const site of Object.keys(styles)){
    const layout=sites[site]?.button_layout;
    if(layout!==hostSites[site]?.button_layout)layouts.set(site,layout);
  }
  const before=hostApplied;
  hostSetLayoutEdit.call(this,styles,sites,...rest);
  if(layouts.size){
    const selector=Array.from(layouts.keys(),site=>'[data-site="'+site+'"]').join(',');
    for(const node of r.querySelectorAll(selector))if(hostOwnsStyle(node))hostButtonLayout(node,layouts.get(node.dataset.site));
  }
  if(layouts.size&&hostApplied===before)hostAdvance();
};
