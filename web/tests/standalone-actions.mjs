import {readFileSync} from 'node:fs';
import {isDeepStrictEqual} from 'node:util';
import {createHash} from 'node:crypto';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';

const records = JSON.parse(readFileSync(process.argv[2], 'utf8'));
let html, activate;
const server = Bun.serve({port: 0, fetch: () => new Response(html, {
  headers: {'content-type': 'text/html', 'cache-control': 'no-store',
    ...(!activate && {'content-security-policy': "script-src 'none'"})}
})});
const browser = await cdpBrowser();
const {sessionId} = await browser.page('about:blank');
const send = (method, params = {}) => browser.cdp.send(method, params, sessionId);
const evaluate = async expression => {
  const result = await send('Runtime.evaluate', {expression, returnByValue: true});
  if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
  return result.result.value;
};
const node = id => `document.querySelector(${JSON.stringify(`[data-testid="${id}"]`)})`;
const key = async (key, code, windowsVirtualKeyCode, text) => {
  await send('Input.dispatchKeyEvent', {type: 'keyDown', key, code, windowsVirtualKeyCode, text});
  await send('Input.dispatchKeyEvent', {type: 'keyUp', key, code, windowsVirtualKeyCode});
};
async function dispatch(record) {
  const control = node(record.control);
  if (record.event.kind === 'press') {
    await evaluate(`${control}.click()`);
  } else if (record.event.kind === 'submit') {
    await evaluate(`${control}.focus()`);
    await key('Enter', 'Enter', 13, '\r');
  } else if (record.event.kind === 'edit') {
    await evaluate(`${control}.focus();${control}.select()`);
    if (record.event.value) await send('Input.insertText', {text: record.event.value});
    else await key('Backspace', 'Backspace', 8);
  } else if (record.event.kind === 'longEdit') {
    await evaluate(`{const field=${control};field.value='a'.repeat(${record.event.length});field.dispatchEvent(new InputEvent('input',{bubbles:true}));}`);
  } else if (record.event.kind === 'cancel') {
    await evaluate(`${control}.focus()`);
    await send('Input.imeSetComposition', {text: '候', selectionStart: 1, selectionEnd: 1});
    if (await evaluate(`${control}.value`) !== '候') throw new Error('Chrome did not mark the composition');
    await send('Input.imeSetComposition', {text: '', selectionStart: 0, selectionEnd: 0});
  } else {
    throw new Error(`Unknown test event ${record.event.kind}`);
  }
}

let page = 0;
async function open(source, name, live) {
  html = source;
  activate = live;
  const query = `?${++page}`;
  await send('Page.navigate', {url: `http://127.0.0.1:${server.port}/${query}`});
  await fixtureReady({evaluate}, name, `location.search===${JSON.stringify(query)}&&document.readyState==='complete'`);
}
const failures = [];
try {
  await send('Page.enable');
  await send('Page.addScriptToEvaluateOnNewDocument', {source: "window.pageErrors=[];addEventListener('error',e=>pageErrors.push(e.message));"});
  for (const record of records) {
    const {name, before, after, runner} = record;
    console.log(JSON.stringify({name, runner, before, after}));
    for (const [index, publication] of record.publications.entries()) {
      const mode = index ? 'development' : 'release';
      if (publication.refusal) {
        failures.push(`${name} ${mode}: publication refused: ${JSON.stringify(publication.refusal)}`);
        continue;
      }
      const settle = () => evaluate(`[${record.reads.map(id => `(()=>{const n=${node(id)};return n?.value??n?.textContent??null})()`).join(',')}]`);
      await open(publication.html, name, false);
      const cold = await settle();
      await open(publication.html, name, true);
      const mounted = await settle();
      const scriptFailure = await evaluate(`[...document.querySelectorAll('script:not([src]):not([type])')].flatMap(node=>{try{new Function(node.textContent);return []}catch(error){return [String(error)]}})`);
      if (record.trusted) {
        await evaluate(`${node(record.control)}.focus()`);
        await send('Input.insertText', {text: 'a'});
        const settled = await settle();
        if (!isDeepStrictEqual(settled, record.trusted)) {
          failures.push(`${name} ${mode}: real input ${JSON.stringify(settled)}, runner ${JSON.stringify(record.trusted)}`);
        }
        await open(publication.html, name, true);
      }
      await dispatch(record);
      const live = await settle();
      const verdict = await evaluate(`[...document.querySelectorAll('*')].find(n=>n.exact)?.exact?.verdict??null`);
      const pageErrors = await evaluate('pageErrors');
      console.log(JSON.stringify({name, mode, cold, mounted, live, verdict, scriptFailure, pageErrors,
        sha256: createHash('sha256').update(html).digest('hex'),
        scriptBytes: new TextEncoder().encode([...html.matchAll(/<script>([^]*?)<\/script>/g)].map(match=>match[1]).join('')).length}));
      const refused = runner !== 'accepted' && runner !== 'no committed input';
      if (scriptFailure.length || pageErrors.length || !isDeepStrictEqual(cold, before)
          || !isDeepStrictEqual(mounted, before) || !isDeepStrictEqual(live, after)
          || (mode === 'development' && refused && verdict !== 'CommitRefused')) {
        failures.push(`${name} ${mode}: ${JSON.stringify({cold, mounted, before, live, after, verdict, scriptFailure, pageErrors})}`);
      }
    }
  }
} finally {
  server.stop(true);
  await browser.close();
}
for (const failure of failures) console.error(failure);
if (failures.length) process.exitCode = 1;
