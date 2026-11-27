import { assertBunVersion } from '../../../web/bun-pin.mjs';
assertBunVersion();
await import('../../../scripts/architectures.mjs');
