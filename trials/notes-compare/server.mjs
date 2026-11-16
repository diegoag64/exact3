import {createServer} from 'node:http';
import {readFileSync,readdirSync,statSync} from 'node:fs';
import {join,extname} from 'node:path';
import {brotliCompressSync,gzipSync,constants} from 'node:zlib';
export const compress=b=>({raw:b.length,br:brotliCompressSync(b,{params:{[constants.BROTLI_PARAM_QUALITY]:11}}).length,gzip:gzipSync(b,{level:9}).length});
export function inventory(root,prefix='') {
  return readdirSync(join(root,prefix)).flatMap(name=>{const path=join(prefix,name);return statSync(join(root,path)).isDirectory()?inventory(root,path):[{path,...compress(readFileSync(join(root,path)))}]});
}
export async function serve(root,kind,fixtures) {
  const files=new Map(inventory(root).map(f=>{const raw=readFileSync(join(root,f.path));return [f.path,{raw,br:brotliCompressSync(raw,{params:{[constants.BROTLI_PARAM_QUALITY]:11}}),gzip:gzipSync(raw,{level:9})}]}));
  const table=files.has('routes.json')?JSON.parse(files.get('routes.json').raw):null;
  const routes=Array.isArray(table)?table:null;
  const state={delay:80,fail:false,saved:false,holdList:false,held:[],requests:[],aborted:[]};
  const server=createServer((req,res)=>{
    if(req.url.startsWith('/__data/')){
      const chunks=[];req.on('data',b=>chunks.push(b));req.on('end',()=>{
        const path=req.url.slice('/__data'.length),record={method:req.method,url:path,body:Buffer.concat(chunks).toString()};state.requests.push(record);
        res.on('close',()=>{if(!res.writableEnded)state.aborted.push(record)});
        const answer=()=>{if(res.destroyed)return;let status=200,name;
          if(req.method==='PATCH'){status=state.fail?500:200;if(status===200)state.saved=true;name='note-2-saved.json'}
          else if(path==='/notes')name=state.saved?'notes-saved.json':'notes.json';
          else if(['/notes/1','/notes/2'].includes(path))name=state.saved&&path==='/notes/2'?'note-2-saved.json':`note-${path.at(-1)}.json`;
          else status=404;
          const raw=status===200?readFileSync(join(fixtures,name)):Buffer.from(JSON.stringify({error:status===500?'save failed':'not found'}));
          send(raw,'application/json',status,false);
        };
        if(state.holdList&&path==='/notes'&&req.method==='GET')state.held.push(answer);else setTimeout(answer,state.delay);
      });return;
    }
    const path=decodeURIComponent(req.url.split('?')[0]);let file=path.slice(1)||'index.html',status=200;
    if(!files.has(file)){
      if(routes){const row=routes.find(r=>{const a=path.split('/'),b=r.pattern.split('/');return a.length===b.length&&b.every((s,i)=>s.startsWith(':')?!!a[i]:s===a[i])});file=row?.document??'404.html';status=row?.status??(row?200:404)}
      else if(!extname(path)) {file=files.has('shell.html')?'shell.html':'index.html';if(table&&!table.routes.some(r=>!r.notfound&&r.pattern.split('/').length===path.split('/').length&&r.pattern.split('/').every((s,i)=>s.startsWith(':')||s===path.split('/')[i])))status=404;}
    }
    if(!files.has(file)){res.writeHead(404);res.end();return}
    send(files.get(file).raw,({'.html':'text/html','.js':'text/javascript','.css':'text/css','.json':'application/json','.svg':'image/svg+xml','.png':'image/png','.ico':'image/x-icon','.webmanifest':'application/manifest+json'})[extname(file)]??'application/octet-stream',status,!file.endsWith('.html'),files.get(file));
    function send(raw,type,status,cache,encoded){
      const encoding=/\bbr\b/.test(req.headers['accept-encoding']??'')?'br':/gzip/.test(req.headers['accept-encoding']??'')?'gzip':null;
      const body=encoding?(encoded?.[encoding]??(encoding==='br'?brotliCompressSync(raw,{params:{[constants.BROTLI_PARAM_QUALITY]:11}}):gzipSync(raw,{level:9}))):raw;
      res.writeHead(status,{'Content-Type':type,'Content-Length':body.length,'Cache-Control':cache?'public, max-age=3600':'no-store','Vary':'Accept-Encoding',...(encoding?{'Content-Encoding':encoding}:{})});res.end(body);
    }
  });
  await new Promise((ok,no)=>{server.once('error',no);server.listen(0,'127.0.0.1',ok)});
  return {kind,state,origin:`http://127.0.0.1:${server.address().port}`,close:async()=>{server.closeAllConnections();await new Promise(ok=>server.close(ok))}};
}
