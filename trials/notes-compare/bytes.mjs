import {readFileSync,writeFileSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {inventory,compress} from './server.mjs';
const [two,three,out='trials/notes-compare/raw']=process.argv.slice(2),network=JSON.parse(readFileSync(join(out,'network.json'))),result={};
const sum=rows=>Object.fromEntries(['raw','br','gzip'].map(k=>[k,rows.reduce((n,r)=>n+r[k],0)]));
for(const [side,root] of [['exact2',two],['exact3',three]]){
  const files=inventory(resolve(root)),pageNames=side==='exact2'?['index.html','shell.html']:['index.html','routes/1.html','404.html'];
  const embedded=pageNames.map(path=>{const html=readFileSync(join(root,path),'utf8'),scripts=[...html.matchAll(/<script\b[^>]*>([\s\S]*?)<\/script>/g)].map(m=>m[1]).filter(Boolean),styles=[...html.matchAll(/<style\b[^>]*>([\s\S]*?)<\/style>/g)].map(m=>m[1]);return {path,scripts:scripts.map(compress),styles:styles.map(compress),identicalScript:side==='exact3'?scripts[0]===readFileSync(join(root,'index.html'),'utf8').match(/<script\b[^>]*>([\s\S]*?)<\/script>/)[1]:null}});
  const routes=['/','/notes/2'].map(route=>{
    const row=network.find(n=>n.side===side&&n.profile==='fast'&&n.route===route);
    const resources=row.responses.filter(r=>r.url.startsWith('/')).map(r=>{
      const category=r.type==='Document'?'document':r.mime.includes('javascript')?'script':r.mime==='text/css'?'style':r.url.startsWith('/__data')?'data':'other';
      let path=r.url.slice(1);if(category==='document')path=side==='exact2'?(route==='/'?'index.html':'shell.html'):(route==='/'?'index.html':'routes/1.html');
      let bytes;if(category==='data')bytes=compress(readFileSync(join('apps/notes/data',r.url.endsWith('/notes')?'notes.json':'note-2.json')));else bytes=files.find(f=>f.path===path);
      if(!bytes)throw Error('No inventory for '+r.url);
      return {url:r.url,category,raw:bytes.raw,br:bytes.br,gzip:bytes.gzip,cacheable:r.headers['Cache-Control']??r.headers['cache-control']};
    });
    return {route,requests:row.requests.length,resources,total:sum(resources),categories:Object.fromEntries(['document','script','style','data','other'].map(k=>[k,sum(resources.filter(r=>r.category===k))]))};
  });
  const warm=network.find(n=>n.side===side&&n.leg==='warm navigation');
  result[side]={routes,embedded,fixtureCorpus:{files:inventory('apps/notes/data'),...sum(inventory('apps/notes/data'))},directory:{files:files.length,...sum(files)},publicFiles:files.filter(f=>!f.path.startsWith('.')),auxiliary:files.filter(f=>f.path.startsWith('.')),warmRequests:warm.requests.map(r=>({method:r.method,url:r.url})),warmResponses:warm.responses.map(r=>({url:r.url,cache:r.cache})),artifacts:files};
}
writeFileSync(join(out,'bytes.json'),JSON.stringify(result,null,2)+'\n');console.log(JSON.stringify(Object.fromEntries(Object.entries(result).map(([side,r])=>[side,{directory:r.directory,routes:r.routes.map(({route,total,requests})=>({route,total,requests}))}]))));
