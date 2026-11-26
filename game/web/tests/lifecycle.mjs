import assert from 'node:assert/strict';
import { limits } from './steps.mjs';
import { rawBrowser } from '../../scripts/check-resources.mjs';

// A separate browser has no automation focus override. Its native tab visibility
// drives the same page and worker as the other acceptance checks.
export async function lifecycle(executable, origin, steps) {
  const raw = await rawBrowser(steps.owner, executable, { name: 'lifecycle', args: ['--enable-unsafe-webgpu'] });
  try {
    const send = (method, params = {}, sessionId) => steps.step(`lifecycle.${method}`, params.expression ?? params.url ?? 'debugger reply', limits.page, () => raw.send(method, params, sessionId));
    const { targetId } = await send('Target.createTarget', { url: `${origin}/check/index.html?held` });
    const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true });
    const evaluate = async expression => {
      const result = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, sessionId);
      assert(!result.exceptionDetails, JSON.stringify(result.exceptionDetails)); return result.result.value;
    };
    for (let n = 0; n < 100 && !await evaluate('!!window.game'); n++) await Bun.sleep(50);
    await evaluate('window.game');
    await evaluate('(async()=>{const game=await window.game; await game.clock("live"); await new Promise(r=>requestAnimationFrame(r)); await game.barrier(); return game.state();})()');
    await evaluate('(async()=>await (await window.game).armResume())()');
    const other = await send('Target.createTarget', { url: 'about:blank' });
    await send('Target.activateTarget', { targetId: other.targetId });
    for (let n = 0; n < 100 && !await evaluate('document.hidden'); n++) await Bun.sleep(20);
    assert.equal(await evaluate('document.hidden'), true, 'page really hidden');
    await evaluate('(async()=>{await (await window.game).barrier()})()');
    const hidden = await evaluate('(async()=>await (await window.game).state())()');
    await Bun.sleep(3000);
    assert.equal((await evaluate('(async()=>await (await window.game).state())()')).tick, hidden.tick, 'hidden world does not tick');
    await send('Target.activateTarget', { targetId });
    const resumed = await evaluate('(async()=>{const game=await window.game; await game.firstResumed(); await game.barrier(); return game.state();})()');
    assert.equal(await evaluate('document.hidden'), false, 'page really resumed');
    assert(resumed.tick - hidden.tick <= resumed.cap, 'no backlog after first resumed callback');
    await send('Browser.close');
    await steps.step('lifecycle.close', 'Chromium child exit', limits.close, () => raw.child.exited);
    return { hidden: true, milliseconds: 3000, ticks: resumed.tick - hidden.tick };
  } finally {
    await raw.close();
  }
}
