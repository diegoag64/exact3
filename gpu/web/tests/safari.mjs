import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { listenOn } from '../../../tools/browser/launch.mjs';

/** A refusal to automate is a named not-run result; settings are never changed. */
export async function safariCheck(origin) {
  if (process.platform !== 'darwin') return { status: 'not run', reason: 'system Safari is unavailable' };
  const temporary = createServer(), port = await listenOn(temporary, 0);
  await new Promise(resolve => temporary.close(resolve));
  const child = spawn('/usr/bin/safaridriver', ['--port', String(port)], { stdio: 'ignore' });
  const exited = new Promise(resolve => { child.once('exit', resolve); child.once('error', resolve); });
  const base = `http://127.0.0.1:${port}`;
  let session;
  const call = async (path, body, method = 'POST') => {
    const response = await fetch(base + path, { method, headers: { 'Content-Type': 'application/json' }, ...(body ? { body: JSON.stringify(body) } : {}), signal: AbortSignal.timeout(45000) });
    const { value } = await response.json();
    if (!response.ok) throw Error(value.message ?? value.error);
    return value;
  };
  try {
    for (let i = 0; i < 30; i++) {
      try { await call('/status', undefined, 'GET'); break; }
      catch { await new Promise(resolve => setTimeout(resolve, 100)); }
    }
    const started = await call('/session', { capabilities: { alwaysMatch: { browserName: 'safari' } } });
    session = started.sessionId;
    await call(`/session/${session}/timeouts`, { script: 40000 });
    await call(`/session/${session}/url`, { url: origin + '/check.html' });
    const result = await call(`/session/${session}/execute/async`, {
      script: 'const done=arguments[0]; const run=()=>window.runChecks?window.runChecks("").then(async result=>({...result,round:await window.roundChecks("")})).then(done,e=>done({error:String(e)})):setTimeout(run,10); run();', args: [],
    });
    return { version: started.capabilities.browserVersion, status: result.error ? 'fail' : 'partial', result, notRun: 'disabled-adapter launch and screenshot parity require a Safari-specific driver path' };
  } catch (error) { return { status: session ? 'fail' : 'not run', reason: error.message }; }
  finally {
    if (session) await call(`/session/${session}`, undefined, 'DELETE').catch(() => {});
    if (child.pid) child.kill('SIGTERM');
    await exited;
  }
}
