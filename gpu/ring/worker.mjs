import { open } from './page.mjs';
import { serve as sharedServe } from './shared/worker.mjs';
export const serve = (create = open, host = globalThis) => sharedServe(create, host);
if (!new URL(import.meta.url).searchParams.has('library')) serve();
