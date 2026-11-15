import {createServer} from 'node:http';
import assert from 'node:assert/strict';

export async function routePayload(request) {
  const command=process.env.EXACT_ROUTES_BINARY?[process.env.EXACT_ROUTES_BINARY,'routes_payload','--ignored','--exact','--nocapture']:
    ['cargo','test','-q','-p','exact-web-routes-check','--test','routes','routes_payload','--','--ignored','--exact','--nocapture'];
  const child=Bun.spawn(command,{cwd:new URL('../..',import.meta.url).pathname,env:{...process.env,EXACT_WEB_ROUTES_REQUEST:JSON.stringify(request)},stdout:'pipe',stderr:'pipe'});
  const [output,error]=await Promise.all([new Response(child.stdout).text(),new Response(child.stderr).text()]);
  assert.equal(await child.exited,0,error);const line=output.split('\n').find(s=>s.startsWith('ROUTES_JSON='));
  assert.ok(line,'engine payload');return JSON.parse(line.slice(12));
}
export async function siteFor(handler,run) {
  const server=createServer(handler);await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  try{return await run(`http://127.0.0.1:${server.address().port}`);}finally{server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}
}
