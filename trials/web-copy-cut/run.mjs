// Trial: patch staged runtime modules, leaving the copied catalogue untouched.
import { readFileSync, writeFileSync, mkdirSync, rmSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { rolldown } from 'rolldown';
import { renderer } from '../../host/web-js/render.mjs';
import { bundleOptions, asyncContext } from '../../host/web-js/bundle-context.mjs';

const root = resolve(import.meta.dir, '../..');
const base = resolve(root, 'target/web-copy-cut');
const cut = ['motion.js', 'markdown.js', 'canvas2d.js', 'transform.js', 'arrange.js', 'flow.js', 'shared.js', 'native.js', 'iframes.js', 'reorder.js', 'dataset.js'];
const fetchOriginal = globalThis.fetch;
globalThis.fetch = (input, init) => String(input) === 'https://products.example/products'
  ? Promise.resolve(Object.defineProperty(new Response(readFileSync(resolve(root, 'apps/web-fixture/products/products.json')), {headers:{'Content-Type':'application/json', 'Cache-Control':'public,max-age=3600'}}), 'url', {value:String(input)}))
  : fetchOriginal(input, init);

for (const [page, app] of [['hello','apps/hello'], ['counter','apps/web-fixture/counter'], ['products','apps/web-fixture/products']]) {
  const out = resolve(base, page), gen = resolve(out, '.gen');
  const child = Bun.spawn(['bun', 'host/web-js/build.mjs', app, '--out', out, '--production', '--render', 'none'], {cwd:root, stdout:'inherit', stderr:'inherit'});
  if (await child.exited) throw Error(`${page}: copied build failed`);
  const removed = [];
  for (const file of cut) {
    const source = readFileSync(resolve(gen,file), 'utf8');
    const names = new Bun.Transpiler({loader:'js'}).scan(source).exports;
    writeFileSync(resolve(gen,file), names.map(name => `export function ${name}(){throw Error('trial removed ${file}:${name}');}`).join('\n'));
    removed.push({file, lines:source.split('\n').length-1});
  }
  // The settled page sheet covers every node these three can show; activation adds no style.
  const main = readFileSync(resolve(gen,'main.js'),'utf8');
  const sheetStart = main.indexOf('const page = typeof document');
  const sheetEnd = main.indexOf('const named =', sheetStart);
  if(sheetStart < 0 || sheetEnd < 0) throw Error('copied sheet loader changed');
  writeFileSync(resolve(gen,'main.js'),main.slice(0,sheetStart)+'const sheet = null;\n'+main.slice(sheetEnd));
  const define = {...bundleOptions.transform.define, 'globalThis.__exactVersion':'""', 'globalThis.__exactBuildNumber':'""'};
  const server = await rolldown({input:resolve(gen,'main-server.js'), transform:{define:{...define, 'globalThis.__exactRender':'true', 'import.meta.url':JSON.stringify(pathToFileURL(resolve(out,'app.js')).href)}}, plugins:[asyncContext()]});
  await server.write({file:resolve(gen,'server.js'), format:'iife', codeSplitting:false});
  await server.close();
  // Delete only this trial's generated chunks before rebundling.
  const { readdirSync } = await import('node:fs');
  for(const f of readdirSync(out)) if(f.endsWith('.js')) rmSync(resolve(out,f));
  const client = await rolldown({input:resolve(gen,'main.js'), transform:{define:{...define, 'globalThis.__exactRender':'false'}}, plugins:[asyncContext()]});
  const built = await client.write({dir:out, format:'esm', minify:true, comments:false, entryFileNames:'app.js', chunkFileNames:'[name]-[hash].js'});
  await client.close();
  const chunks = built.output.filter(f=>f.type==='chunk');
  const preloads = chunks.map(f=>`<link rel="modulepreload" href="./${f.fileName}">`).join('\n');
  const shell = readFileSync(resolve(out,'shell.html'),'utf8').replace(/<link rel="modulepreload"[^>]+>\n?/g,'').replace('<style>',preloads+'\n<style>');
  writeFileSync(resolve(out,'shell.html'),shell);
  const render = renderer(out);
  const urls = page === 'hello' ? ['/'] : page === 'counter' ? ['/counter'] : JSON.parse(readFileSync(resolve(root,app,'app.json'))).web.url_states;
  const routes = {};
  for(const [i,url] of urls.entries()) {
    const result = await render('http://trial.invalid'+url);
    if(!result.settled || result.failed.length) throw Error(`${page} ${url}: ${JSON.stringify({settled:result.settled,failed:result.failed})}`);
    const file = `case-${i}.html`;
    const html = page === 'counter' ? result.html : result.html.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,'').replace(/<link rel="modulepreload"[^>]+>\n?/g,'');
    writeFileSync(resolve(out,file),html);
    routes[url]=file;
  }
  const modules = [...new Set(chunks.flatMap(c=>Object.entries(c.modules).filter(([,m])=>m.renderedLength>0).map(([id])=>id)))];
  // Conservative linked-module count: nonblank, non-comment lines in every retained module.
  const lines = modules.filter(id=>id.startsWith(gen+'/') && !/\/(app|main)\.js$/.test(id)).reduce((sum,id)=>sum+readFileSync(id,'utf8').split('\n').filter(l=>l.trim() && !/^(\/\/|\/\*|\*|\*\/)/.test(l.trim())).length,0);
  writeFileSync(resolve(out,'trial.json'),JSON.stringify({routes, removed, semantic_lines:page === 'counter' ? lines : 0, modules:modules.map(id=>id.slice(gen.length+1))},null,2));
  console.log(`${page}: cut ${removed.length} modules; ${lines} retained semantic module lines`);
}
const count = ['active.rs','lowering.rs'].reduce((n,f)=>n+readFileSync(resolve(root,'web/src',f),'utf8').split('\n').filter(l=>l.trim()&&!/^(\/\/|\/\*|\*|\*\/)/.test(l.trim())).length,0);
writeFileSync(resolve(base,'fresh-lines.json'),JSON.stringify(count));
const check=Bun.spawn(['bun','test','web/tests/browser.test.mjs','--test-name-pattern','step 2a'],{cwd:root,env:{...process.env,EXACT_WEB_TRIAL:base},stdout:'inherit',stderr:'inherit'});
if(await check.exited)throw Error('step 2a browser cases failed');
