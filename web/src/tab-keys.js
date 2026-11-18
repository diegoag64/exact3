const m=[...p.querySelectorAll(t+":not(:scope "+s+" *,dialog:not([open]) *)")];
if(i<2!=(i%2==0&&getComputedStyle(p).direction=="rtl"))m.reverse();
for(let j=m.indexOf(n),k=m.length;j>=0&&--k;){
    const el=m[++j%m.length];
    if(p.contains(el.closest("[inert],[aria-disabled=true]"))||!el.checkVisibility({visibilityProperty:1}))continue;
    if(![...el.getClientRects()].some(r=>r.width*r.height))continue;
    el.focus();
    return document.activeElement===el&&e.preventDefault();
}
