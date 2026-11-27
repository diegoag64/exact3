import { assertBunVersion } from '../../../web/bun-pin.mjs';
assertBunVersion();
import { build, serve } from '../../../web/build.mjs';

const args = ['bun', 'build.mjs', '--game', 'lantern-field', ...process.argv.slice(2)];
const { game, dist } = await build(args);
if (process.argv.includes('--serve')) console.log(`${game.title}: http://127.0.0.1:${serve(8000, dist).port}`);
