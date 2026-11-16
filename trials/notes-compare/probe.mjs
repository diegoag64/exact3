export function install(options={}){
  const measure=options.measure!==false;
  const native=fetch;self.readings={paint:[],lcp:[],tasks:[],shifts:[],events:[],requests:[]};
  if(measure)for(const [type,key] of [['paint','paint'],['largest-contentful-paint','lcp'],['longtask','tasks'],['layout-shift','shifts'],['event','events']])try{new PerformanceObserver(list=>readings[key].push(...list.getEntries().map(e=>e.toJSON()))).observe({type,buffered:true,...(type==='event'?{durationThreshold:16}:{})})}catch{}
  self.fetch=(url,options)=>{
    if(measure)readings.requests.push({url:String(url),method:options?.method??'GET',body:options?.body??'',start:performance.now()});
    return native(String(url).replace('https://notes.example','/__data'),options).then(response=>{if(String(url).startsWith('https://notes.example'))Object.defineProperty(response,'url',{value:String(url)});return response});
  };
  self.present=async(test)=>{
    const start=performance.now();while(!test()){if(performance.now()-start>12000)throw Error('content deadline');await new Promise(r=>setTimeout(r,5))}
    await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));return performance.now();
  };
}
export const visible=`(()=>{const visible=n=>{const s=getComputedStyle(n),r=n.getBoundingClientRect();return s.visibility!=='hidden'&&s.display!=='none'&&r.width>0&&r.height>0};return [...document.querySelectorAll('body *')].filter(n=>visible(n)&&n.children.length===0&&!['SCRIPT','STYLE'].includes(n.tagName)).map(n=>({tag:n.tagName,id:n.getAttribute('data-testid'),text:n.value??n.innerText}));})()`;
export const ready=route=>route==='/'?`document.querySelector('[data-testid="title-1"]')?.textContent==='Groceries'`:`document.querySelector('[data-testid="title"]')?.value==='Ideas'`;
