import { assertBunVersion } from '../bun-pin.mjs';
assertBunVersion();
import { Owner } from '../../scripts/check-owner.mjs';
import { connectedBrowser, ownedDirectory, ownedProcess, ownedServer, reportCleanup } from '../../scripts/check-resources.mjs';
const { chromium } = await import('../../../tools/browser/launch.mjs');
import { safariCheck } from '../../../gpu/web/tests/safari.mjs';

const mode = process.argv[2], owner = new Owner();
const result = await owner.run(async () => {
  const directory = await ownedDirectory(owner).ready;
  const server = await ownedServer(owner, () => Bun.serve({ port: 0, hostname: '127.0.0.1', fetch: () => new Response('owned') })).ready;
  console.error(JSON.stringify({ step: 'fixture.server', directory, port: server.port }));
  if (mode === 'ignores-term') {
    const entry = ownedProcess(owner, [process.execPath, '-e', `process.on('SIGTERM', () => {}); console.error(JSON.stringify({step:'ignores-term',pid:process.pid})); setInterval(() => {}, 1000);`]);
    await (await entry.ready).exited;
  } else if (['profile-removal', 'ordinary-cleanup'].includes(mode)) {
    await connectedBrowser(owner, chromium({ needs: ['gpu'] }).executable, { name: mode, ...(mode === 'profile-removal' ? { remove: () => new Promise(() => {}) } : {}) });
    console.error(JSON.stringify({ step: 'fixture.ready' }));
    if (mode === 'profile-removal') await new Promise(() => {});
  } else if (mode === 'safari') {
    await safariCheck(`http://127.0.0.1:${server.port}`, owner, { driver: [process.execPath, 'game/web/tests/driver-standin.mjs'], stdio: 'inherit' });
  } else throw Error('unknown child fixture');
});
reportCleanup(result);
process.exit(result.status);
