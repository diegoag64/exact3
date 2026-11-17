// Relations read the presented development surface. Browser-only facts are
// text ranges, intrinsic word widths, scroll extents and the external AX tree.
export function observe(task,condition) {
  const host=document.body.sessionHost;
  if(!host)throw Error('the publication has no session surface');
  const nodes=Object.fromEntries(task.named.map(id=>[id,host.node(id)]));
  const rect=e=>{if(!e)return null;const b=e.getBoundingClientRect();return {x:b.x,y:b.y,w:b.width,h:b.height,end:b.right,bottom:b.bottom};};
  const boxes=Object.fromEntries(Object.entries(nodes).map(([id,e])=>[id,rect(e)]));
  const contentRect=e=>{if(!e)return null;const b=rect(e),s=getComputedStyle(e),n=p=>parseFloat(s[p])||0;const x=b.x+n('borderLeftWidth')+n('paddingLeft'),y=b.y+n('borderTopWidth')+n('paddingTop'),end=b.end-n('borderRightWidth')-n('paddingRight'),bottom=b.bottom-n('borderBottomWidth')-n('paddingBottom');return{x,y,end,bottom,w:end-x,h:bottom-y};};
  const failures=[];
  const add=(name,ok)=>{if(!ok)failures.push(name);};
  const eps=.75,inside=(a,b)=>a&&b&&a.x>=b.x-eps&&a.y>=b.y-eps&&a.end<=b.end+eps&&a.bottom<=b.bottom+eps;
  for(const id of task.named)add(`${id}: present`,!!nodes[id]);
  const screen=boxes.screen;
  add('viewport inline containment',screen&&screen.x>=-eps&&screen.end<=innerWidth+eps);
  for(const [id,e] of Object.entries(nodes)){
    if(!e)continue;const b=boxes[id],style=getComputedStyle(e);
    if(style.display==='none'||e.hidden)continue;
    const walk=document.createTreeWalker(e,NodeFilter.SHOW_TEXT);let t;
    while(t=walk.nextNode()){
      if(!t.textContent.trim()||['SCRIPT','STYLE','TEMPLATE'].includes(t.parentElement?.tagName))continue;
      const parent=t.parentElement,ps=getComputedStyle(parent),pb=rect(parent);
      if(ps.display==='none'||parent.getClientRects().length===0)continue;
      const range=document.createRange();range.selectNodeContents(t);
      for(const line of range.getClientRects()){
        for(let ancestor=parent;ancestor;ancestor=ancestor.parentElement){
          const style=getComputedStyle(ancestor),box=rect(ancestor);
          if(/auto|scroll/.test(style.overflowX+' '+style.overflowY))continue;
          const intentional=task.truncate?.some(id=>nodes[id]===ancestor)&&style.textOverflow==='ellipsis';
          const x=!intentional&&/hidden|clip/.test(style.overflowX),y=/hidden|clip/.test(style.overflowY);
          if(x||y)add(`${id}: text not clipped`,(!x||(line.right<=box.end+eps&&line.left>=box.x-eps))&&(!y||(line.bottom<=box.bottom+eps&&line.top>=box.y-eps)));
        }
      }
      const canvas=document.createElement('canvas'),ctx=canvas.getContext('2d');ctx.font=ps.font;
      const truncated=task.truncate?.some(id=>nodes[id]===parent);
      const words=truncated?['…']:ps.overflowWrap==='anywhere'?[...t.textContent]:t.textContent.trim().split(/\s+/);
      const minimum=Math.max(0,...words.map(w=>ctx.measureText(w).width));
      add(`${id}: unbreakable content has room`,pb.w+eps>=minimum);
    }
  }
  const controlNode=nodes[task.control],positions=[];
  for(let p=controlNode?.parentElement;p;p=p.parentElement)positions.push([p,p.scrollLeft,p.scrollTop]);
  controlNode?.scrollIntoView({block:'nearest',inline:'nearest'});
  const control=rect(controlNode);
  add('control reachable',control&&control.w>0&&control.h>0&&control.x>=-eps&&control.end<=innerWidth+eps&&control.y>=-eps&&control.bottom<=innerHeight+eps);
  for(const [p,x,y]of positions)p.scrollTo(x,y);
  for(const relation of task.relations){
    const a=boxes[relation.child??relation.first??relation.port],b=relation.parent?contentRect(nodes[relation.parent]):boxes[relation.second??relation.last];
    const label=JSON.stringify(relation);
    switch(relation.kind){
      case 'inside':add(label,inside(a,b));break;
      case 'at_start':add(label,a&&b&&(condition.direction==='ltr'?Math.abs(a.x-b.x)<eps:Math.abs(a.end-b.end)<eps));break;
      case 'after_block':add(label,a&&b&&b.y>=a.bottom-eps);break;
      case 'ratio':add(label,a&&Math.abs(a.w/a.h-relation.value)<.02);break;
      case 'panes':{
        const first=boxes[relation.first],second=boxes[relation.second],parent=boxes[relation.parent];
        if(condition.width>=relation.break_at){add(label,first&&second&&Math.abs(first.w-second.w)<eps&&Math.abs(first.h-second.h)<eps&&(condition.direction==='ltr'?first.end<=second.x+eps:second.end<=first.x+eps)&&inside(first,parent)&&inside(second,parent));}
        else add(label,first&&second&&first.bottom<=second.y+eps&&Math.abs(first.h-second.h)<eps&&inside(first,parent)&&inside(second,parent));break;
      }
      case 'responsive_grid':{const r=relation.ids.map(id=>boxes[id]);const two=condition.width>=768;add(label,r.every(Boolean)&&r.every(x=>Math.abs(x.w-r[0].w)<eps)&&(two?Math.abs(r[0].y-r[1].y)<eps&&r[2].y>=r[0].bottom-eps:r.slice(1).every((x,i)=>x.y>=r[i].bottom-eps)));break;}
      case 'truncate_order':{const first=nodes[relation.first],second=nodes[relation.second];const clipped=e=>e.scrollWidth>e.clientWidth+eps;add(label,first&&second&&(!clipped(second)||clipped(first))&&getComputedStyle(first).textOverflow==='ellipsis'&&getComputedStyle(second).textOverflow==='ellipsis');break;}
      case 'never_truncate':{const e=nodes[relation.child],r=document.createRange();if(!e){add(label,false);break;}r.selectNodeContents(e);const b=rect(e);add(label,[...r.getClientRects()].every(r=>r.left>=b.x-eps&&r.right<=b.end+eps)&&getComputedStyle(e).textOverflow!=='ellipsis');break;}
      case 'wrapped_order':{const r=relation.ids.map(id=>boxes[id]);add(label,r.every(Boolean)&&r.slice(1).every((x,i)=>x.y>=r[i].bottom-eps||(Math.abs(x.y-r[i].y)<eps&&(condition.direction==='ltr'?x.x>=r[i].end-eps:x.end<=r[i].x+eps))));break;}
      case 'inline_gaps':{const r=relation.ids.map(id=>boxes[id]);add(label,r.every(Boolean)&&r.slice(1).every((x,i)=>Math.abs(x.y-r[i].y)<eps&&Math.abs((condition.direction==='ltr'?x.x-r[i].end:r[i].x-x.end)-relation.gap)<eps));break;}
      case 'fixed_size':add(label,a&&Math.abs(a.w-relation.width)<eps&&Math.abs(a.h-relation.height)<eps);break;
      case 'corner':add(label,a&&b&&Math.abs(a.y-b.y)<eps&&(condition.direction==='ltr'?Math.abs(a.end-b.end)<eps:Math.abs(a.x-b.x)<eps));break;
      case 'inline_content':{const p=nodes[relation.parent],first=nodes[relation.first],second=nodes[relation.second];add(label,p&&first&&second&&p.contains(first)&&p.contains(second)&&!!(first.compareDocumentPosition(second)&Node.DOCUMENT_POSITION_FOLLOWING)&&getComputedStyle(first).display==='inline'&&getComputedStyle(second).display==='inline');break;}
      case 'numeric_columns':for(const ids of relation.columns){const boxes=ids.map(id=>rect(nodes[id]));add(label,boxes.every(Boolean)&&boxes.every(b=>Math.abs(b.end-boxes[0].end)<eps&&Math.abs(b.x-boxes[0].x)<eps));}break;
      case 'sticky_scroll':{const port=nodes[relation.port],header=nodes[relation.header];if(!port||!header){add(label,false);break;}const old=port.scrollTop;port.scrollTop=120;add(label,Math.abs(rect(header).y-contentRect(port).y)<eps);port.scrollTop=old;break;}
      case 'scroll_reachable':{
        const port=nodes[relation.port],last=nodes[relation.last];
        if(!port||!last){add(label,false);break;}
        const positions=[];for(let n=port;n;n=n.parentElement)positions.push([n,n.scrollLeft,n.scrollTop]);
        last.scrollIntoView({block:'end',inline:'nearest'});const end=rect(last),p=rect(port);
        add(label,/auto|scroll/.test(getComputedStyle(port).overflowY)&&port.scrollHeight>port.clientHeight&&end.bottom<=p.bottom+eps&&end.bottom>p.y);
        for(const [n,x,y]of positions)n.scrollTo(x,y);break;
      }
      default:add(`unknown relation ${relation.kind}`,false);
    }
  }
  for(const floor of task.acceptance_floor??[])add(`generated content accepted: ${floor.selector}`,document.querySelectorAll(floor.selector).length>=floor.minimum);
  const entries=Object.entries(nodes).filter(([,e])=>e);
  for(let i=0;i<entries.length;i++)for(let j=i+1;j<entries.length;j++){
    const [ai,a]=entries[i],[bi,b]=entries[j];if(a.parentElement!==b.parentElement)continue;
    const fragments=e=>[...e.getClientRects()].map(r=>({x:r.x,y:r.y,end:r.right,bottom:r.bottom}));
    add(`${ai}/${bi}: named siblings do not overlap`,fragments(a).every(x=>fragments(b).every(y=>Math.min(x.end,y.end)-Math.max(x.x,y.x)<=eps||Math.min(x.bottom,y.bottom)-Math.max(x.y,y.y)<=eps)));
  }
  const focus=[...document.querySelectorAll('button,input,select,textarea,a[href],[tabindex]')].filter(e=>e.getClientRects().length&&!e.disabled&&e.tabIndex>=0);
  add('focus follows reading order',focus.every(e=>e.tabIndex===0));
  return {frame:host.frame(),boxes,failures:[...new Set(failures)],focus:focus.map(e=>e.dataset.testid||e.getAttribute('aria-label')||e.textContent.trim())};
}

export function wrong(task,condition,seed){
  const node=id=>document.body.sessionHost.node(id),text=node(task.text_target),control=node(task.control),screen=node('screen');
  switch(seed){
    case 'clipped-text':text.style.cssText+=';height:1px;max-height:1px;overflow:hidden;flex:none';break;
    case 'one-width-overflow':if(condition.width===320)screen.style.width=`${condition.width+20}px`;break;
    case 'mirrored-direction':if(condition.direction==='rtl'){node(task.rtl_container??'panes').style.direction='ltr';control.style.alignSelf='flex-start';control.style.width='fit-content';control.style.maxWidth='50%';}break;
    case 'missing-element':text.remove();break;
    case 'unreachable-control':control.style.position='fixed';control.style.top='200vh';break;
    case 'squeezed-content':if(condition.font===53){text.style.cssText+=';width:1px;max-width:1px;flex:none;white-space:nowrap';control.style.position='absolute';control.style.left=`${text.getBoundingClientRect().x}px`;}break;
    default:throw Error(`unknown wrong solution ${seed}`);
  }
}
