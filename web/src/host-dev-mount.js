filter(n=>sites.includes(+n.dataset.site)).map(n=>{
    const keys=[];let row;
    for(let e=n;e&&e!==r;e=e.parentElement){
      const identity=e.dataset.k||'',scoped=/^(?:n\d+|m\d+-\d+)(\[.*)$/s.exec(identity);
      if(scoped){
        let frames;try{frames=JSON.parse(scoped[1]);}catch{throw Error('Invalid emitted row frames; rebuild the development publication');}
        if(!Array.isArray(frames)||frames.some(f=>!Array.isArray(f)||f.length!==2||!Number.isInteger(f[0])||typeof f[1]!=='string'||!/:\d+$/.test(f[1])))throw Error('Invalid emitted row frame; rebuild the development publication');
        keys.push(...frames.map(([,key])=>key.slice(0,key.lastIndexOf(':'))));break;
      }
      const m=/^n\d+(r\d+:.*):\d+$/.exec(identity);if(m&&m[1]!==row){row=m[1];keys.unshift(row.slice(row.indexOf(':')+1));}
    }
    return {site:+n.dataset.site,keys,node:null,test_id:n.dataset.testid??null};
  }),
