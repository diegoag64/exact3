import '../../web/bun-pin.mjs';
import { appendFile } from 'node:fs/promises';
import assert from 'node:assert/strict';
import { commands, gameURL, interrupted, leaveTab, now, retryCleanup, runPage, stopped } from './device.mjs';
import { options } from './serve.mjs';
import { thermalMonitor } from './thermal.mjs';

export async function android(opts, runtime = {}, selected) {
  assert(Boolean(opts.page) !== Boolean(opts.pages), 'choose --page or a comma-separated --pages list');
  const pages = opts.pages?.split(',') ?? [opts.page], rounds = Number(opts.rounds ?? 1);
  assert(pages.every(Boolean) && Number.isSafeInteger(rounds) && rounds > 0, 'choose nonempty pages and a positive round count');
  const env = runtime.env ?? process.env, dry = opts.dry, adb = commands('adb', runtime, dry), pkg = 'com.android.chrome';
  const connected = (await adb(['devices', '-l'])).split('\n').flatMap(line => {
    const m = /^(\S+)\s+device(?:\s|$)/.exec(line);
    return m && !m[1].startsWith('emulator-') && !m[1].includes(':') ? [m[1]] : [];
  });
  const serial = env.ANDROID_SERIAL ?? (dry ? '<redacted>' : connected.length === 1 && connected[0]);
  assert(dry || connected.includes(serial), 'need one connected phone, or an attached ANDROID_SERIAL');
  selected?.(serial);
  const phone = (args, settings) => adb(['-s', serial, ...args], settings);
  const shell = (args, settings) => phone(['shell', ...args], settings);
  const path = await phone(['get-devpath']);
  assert(dry || path.startsWith('usb:'), 'select a phone connected by USB');
  const redact = text => text.replaceAll(serial, '<redacted>');
  const model = redact(await shell(['getprop', 'ro.product.model']));
  const system = redact(await shell(['getprop', 'ro.build.version.release']));
  const browser = /versionName=(\S+)/.exec(redact(await shell(['dumpsys', 'package', pkg])))?.[1];
  const device = { model, system, browser, thermal: [], thermalLimit: 'A status that rises and clears between two polls is unseen.' };
  const pid = () => shell(['pidof', pkg], { allowed: [0, 1] });
  const visit = async (url, signal) => {
    const result = await shell(['am', 'start', '-a', 'android.intent.action.VIEW', '-d', url, '-n', pkg + '/com.google.android.apps.chrome.Main',
      '--es', 'com.android.browser.application_id', 'exact3-game-reading'], {signal});
    assert(!/Error:|Exception/.test(result), 'Chrome refused navigation; check the selected browser');
  };
  const mapped = async endpoint => (await phone(['reverse', '--list'])).split('\n')
    .some(line => line.trim().split(/\s+/).at(-2) === endpoint);
  if (dry) {
    const endpoint = 'tcp:' + (opts.port ?? 8765);
    await pid();
    await mapped(endpoint);
    await shell(['dumpsys', 'battery']); await shell(['dumpsys', 'thermalservice']);
    await phone(['reverse', '--no-rebind', endpoint, endpoint]);
    await visit(gameURL('http://127.0.0.1:' + (opts.port ?? 8765) + '/#dry', opts.trees));
    await visit('http://127.0.0.1:' + (opts.port ?? 8765) + '/finish#dry');
    console.log('If Chrome began stopped, restore and verify it:');
    await shell(['am', 'force-stop', pkg]); await pid();
    await phone(['reverse', '--remove', endpoint]); await phone(['reverse', '--list']);
    return;
  }
  assert(model && system && browser, 'read the model, system and Chrome version before launch');
  console.log(model + ', Android ' + system + ', Chrome ' + browser);
  await interrupted(async controller => {
    const monitor = thermalMonitor(shell, device, runtime, controller);
    let count = 0, lastEnd, cooldown;
    try {
      for (let round = 0; round < rounds; round++) for (let i = 0; i < pages.length; i++) {
        const page = pages[(round + i) % pages.length];
        let running, mapping, acquired = false, launched, startIndex;
        const outcome = await runPage({ ...opts, page }, device, runtime, controller, {
          async before() {
            if (!count) await monitor.start();
            startIndex = device.thermal.length - 1;
          },
          async open(server, signal) {
            running = await pid();
            signal.throwIfAborted();
            const endpoint = 'tcp:' + server.port;
            assert(!(await mapped(endpoint)), 'reverse mapping exists; choose an unused --port');
            signal.throwIfAborted();
            mapping = endpoint;
            await phone(['reverse', '--no-rebind', endpoint, endpoint], {signal});
            acquired = true;
            signal.throwIfAborted();
            launched = true;
            await visit(gameURL(server.launchURL, opts.trees), signal);
          },
          async close(server, posted, outstanding) {
            if (launched) {
              await retryCleanup('tab', () => leaveTab(server, visit, runtime, posted), outstanding);
              if (!running) await retryCleanup('Chrome process', async () => {
                await shell(['am', 'force-stop', pkg]);
                assert(!(await pid()), 'Chrome is still running');
              }, outstanding);
            }
            if (mapping) await retryCleanup('mapping', async () => {
              if (await mapped(mapping)) {
                // A lost creation reply cannot establish ownership of a competing mapping.
                assert(acquired, 'mapping ownership unconfirmed');
                await phone(['reverse', '--remove', mapping]);
              }
              assert(!(await mapped(mapping)), 'reverse mapping remains');
            }, outstanding);
          },
          async final() {
            if (count + 1 === pages.length * rounds || controller.signal.aborted) await monitor.stop();
            await monitor.final();
            lastEnd = now(runtime);
          },
          extra: () => ({ round: round + 1, thermalStartIndex: startIndex, cooldown }),
        });
        count++;
        if (outcome.state === 'incomplete') console.log('Incomplete route in run ' + count + '; see the saved slots');
        if (count < pages.length * rounds && !controller.signal.aborted) {
          cooldown = await monitor.cool(lastEnd).catch(error => controller.abort(error));
        }
        const later = controller.signal.reason;
        if (later) {
          await appendFile(opts.out, JSON.stringify({ scope: 'sitting', device, outcome: stopped(later) }) + '\n');
          throw later;
        }
      }
    } catch (error) {
      controller.abort(error);
      throw controller.signal.reason;
    } finally {
      await monitor.stop();
      const peak = device.thermal.reduce((highest, row) => Number.isFinite(row.c) ? Math.max(highest, row.c) : highest, -Infinity);
      console.log('PHONE runs=' + count + ' start=' + (device.thermal[0]?.c ?? 'unavailable') + ' peak=' + (Number.isFinite(peak) ? peak : 'unavailable') +
        ' end=' + (device.thermal.at(-1)?.c ?? 'unavailable') + ' °C outcome=' + (controller.signal.aborted ? 'stopped' : 'completed') + ' out=' + redact(opts.out));
    }
  });
}
export async function main(opts, runtime = {}) {
  let selector;
  try { await android(opts, runtime, value => { selector = value; }); }
  catch (error) {
    const diagnostic = [error.code, error.message].filter(Boolean).join(' ');
    console.error(selector ? diagnostic.replaceAll(selector, '<redacted>') : diagnostic);
    return error.status ?? 1;
  }
  return 0;
}
if (import.meta.main) process.exitCode = await main(options('page pages rounds out port trees dry'));
