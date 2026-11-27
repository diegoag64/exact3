import { createServer } from 'node:http';
import { ownedProcess, ownedServer } from '../../../game/scripts/check-resources.mjs';

/** A refusal to automate is a named not-run result; settings are never changed. */
export async function safariCheck(origin, owner, { driver = ['/usr/bin/safaridriver'], stdio = 'ignore' } = {}) {
  const { listenOn } = await import('../../../tools/browser/launch.mjs');
  if (process.platform !== 'darwin') return { status: 'not run', reason: 'system Safari is unavailable' };
  const temporary = ownedServer(owner, () => createServer(), server => listenOn(server, 0));
  const port = (await temporary.ready).address().port;
  await owner.release(temporary);
  const driverProcess = ownedProcess(owner, [...driver, '--port', String(port)], { stdio });
  const child = await driverProcess.ready;
  console.error(JSON.stringify({ step: 'safari.process', pid: child.pid, port }));
  const base = `http://127.0.0.1:${port}`, abort = new AbortController();
  let session;
  const entries = [driverProcess];
  const call = async (path, body, method = 'POST') => {
    const response = await fetch(base + path, { method, headers: { 'Content-Type': 'application/json' }, ...(body ? { body: JSON.stringify(body) } : {}), signal: AbortSignal.any([abort.signal, AbortSignal.timeout(45000)]) });
    const { value } = await response.json();
    if (!response.ok) throw Error(value.message ?? value.error);
    return value;
  };
  try {
    for (let i = 0; i < 30 && !owner.closing; i++) {
      try { await call('/status', undefined, 'GET'); break; }
      catch { await new Promise(resolve => setTimeout(resolve, 100)); }
    }
    const ticket = owner.acquire({ name: 'Safari session', phase: -1,
      begin: () => call('/session', { capabilities: { alwaysMatch: { browserName: 'safari' } } }),
      release: value => call(`/session/${value.sessionId}`, undefined, 'DELETE'),
      force: async () => { abort.abort(); await owner.release(driverProcess); },
    });
    entries.push(ticket);
    const started = await ticket.ready;
    session = started.sessionId;
    console.error(JSON.stringify({ step: 'safari.session', pid: child.pid, session }));
    await call(`/session/${session}/timeouts`, { script: 40000 });
    await call(`/session/${session}/url`, { url: origin + '/check.html' });
    const result = await call(`/session/${session}/execute/async`, {
      script: 'const done=arguments[0]; const run=()=>window.runChecks?window.runChecks("").then(async result=>({...result,round:await window.roundChecks("")})).then(done,e=>done({error:String(e)})):setTimeout(run,10); run();', args: [],
    });
    return { version: started.capabilities.browserVersion, status: result.error ? 'fail' : 'partial', result, notRun: 'disabled-adapter launch and screenshot parity require a Safari-specific driver path' };
  } catch (error) { return { status: session ? 'fail' : 'not run', reason: error.message }; }
  finally { await owner.releaseAll(entries); abort.abort(); }
}
