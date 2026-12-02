// Executes the emitted fixture's own script and compares the same inputs as Chrome.
import vm from 'node:vm';
class Node {
  constructor(tag){this.tagName=tag.toUpperCase();this.localName=tag.toLowerCase();this.childNodes=[];this.attrs={};this.dataset={};this.parentElement=null;this.listeners=new Map();this.value='';this.defaultValue='';this.scrollLeft=0;this.scrollTop=0;this.scrollWidth=600;this.scrollHeight=800;this.clientWidth=200;this.clientHeight=100;}
  get isConnected(){return this.parentElement?this.parentElement.isConnected:!!this._connected;}
  set isConnected(v){this._connected=v;}
  get children(){return this.childNodes.filter(n=>n instanceof Node);}
  get firstElementChild(){return this.children[0]??null;}
  get firstChild(){return this.childNodes[0]??null;}
  get nextElementSibling(){const a=this.parentElement.children;return a[a.indexOf(this)+1]??null;}
  get textContent(){return this.childNodes.map(n=>n instanceof Node?n.textContent:n.data).join('');}
  set textContent(v){for(const n of this.children)n.parentElement=null;this.childNodes=[{data:String(v)}];}
  setAttribute(k,v){this.attrs[k]=String(v);if(k.startsWith('data-'))this.dataset[k.slice(5)]=String(v);}
  getAttribute(k){return this.attrs[k]??null;}
  matches(){return false;}
  closest(){return null;}
  setSelectionRange(){}
  querySelectorAll(){return [];}
  insertBefore(n,cursor){n.remove();n.parentElement=this;const i=cursor?this.childNodes.indexOf(cursor):-1;if(i<0)this.childNodes.push(n);else this.childNodes.splice(i,0,n);}
  remove(){if(this.parentElement){const a=this.parentElement.childNodes;a.splice(a.indexOf(this),1);this.parentElement=null;}}
  contains(n){return n===this||this.children.some(c=>c.contains(n));}
  addEventListener(type,run){if(!this.listeners.has(type))this.listeners.set(type,[]);this.listeners.get(type).push(run);}
  dispatch(type,props={}){const e={type,target:this,stopPropagation(){},...props};const value=this['on'+type]?.(e);for(const run of this.listeners.get(type)||[])run(e);return value!==false;}
  find(id){return this.dataset.testid===id?this:this.children.map(c=>c.find(id)).find(Boolean);}
}
const pages=JSON.parse(await Bun.stdin.text()),traces=[];
for(const html of pages){
  const root=new Node('body'),frames=[];root.isConnected=true;
  let requests=0;
  const document={activeElement:null,currentScript:{parentElement:root,parentNode:root,replaceWith(){},remove(){}},createElement:tag=>new Node(tag)};
  const context=vm.createContext({document,crypto,AbortController,console,performance,queueMicrotask,setTimeout,clearTimeout,addEventListener(){},requestAnimationFrame:f=>frames.push(f),fetch:async()=>{requests++;return {status:200,ok:true,headers:new Headers({'content-type':'application/json'}),text:async()=>'[]'};}});
  const scripts=[...html.matchAll(/<script>([\s\S]*?)<\/script>/g)];
  if(scripts.filter(([,js])=>js.includes('const r=document.currentScript.parentElement;')).length!==1)throw Error('fixture must exercise one emitted activation script');
  for(const [,js] of scripts)vm.runInContext(js,context);
  for(let i=0;i<5;i++)await new Promise(done=>setTimeout(done,0));
  if(requests!==1)throw Error(`the real page script must request once, got ${requests}`);
  const state=()=>root.find('state').textContent;
  const states=[state()];
  const dispatch=(id,event,props)=>{root.find(id).dispatch(event,props);states.push(state());};
  dispatch('press','click');
  const input=root.find('input');
  if(input.dispatch('beforeinput')){input.value='typed';input.dispatch('input',{isComposing:false});}states.push(state());
  dispatch('focus','focus');dispatch('blur','blur');
  dispatch('key','keydown',{key:'Enter'});dispatch('keyup','keyup',{key:'Escape'});dispatch('keycapture','keydown',{key:'Tab'});
  root.find('change').value='committed';dispatch('change','change');
  dispatch('focusin','focusin');dispatch('focusout','focusout');
  const scroll=root.find('scroll');scroll.scrollLeft=30;scroll.scrollTop=80;
  for(let i=0;i<3;i++)scroll.dispatch('scroll');
  for(const frame of frames.splice(0))frame();states.push(state());
  scroll.dispatch('scroll');root.isConnected=false;for(const frame of frames.splice(0))frame();
  traces.push({states,retired:state()});
}
console.log(JSON.stringify(traces));
