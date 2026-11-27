import { assertBunVersion } from '../bun-pin.mjs';
assertBunVersion();
// The driver protocol, held in a child when Safari automation is unavailable.
const port = Number(process.argv[process.argv.indexOf('--port') + 1]);
let session = false;
const server = Bun.serve({ port, hostname: '127.0.0.1', async fetch(request) {
  const path = new URL(request.url).pathname;
  if (path === '/session' && request.method === 'POST') {
    session = true;
    return Response.json({ value: { sessionId: 'owned', capabilities: { browserVersion: 'stand-in' } } });
  }
  if (path === '/session/owned' && request.method === 'DELETE') {
    session = false;
    console.log(JSON.stringify({ step: 'stand-in.session-released' }));
  }
  if (path.endsWith('/execute/async')) return new Promise(() => {});
  return Response.json({ value: {} });
} });
process.on('SIGTERM', () => {
  console.log(JSON.stringify({ step: 'stand-in.exit', session }));
  server.stop(true);
  process.exit(session ? 1 : 0);
});
