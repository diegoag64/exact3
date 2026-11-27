import { assertBunVersion } from '../../../web/bun-pin.mjs';
assertBunVersion();
import { dirname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "dist");
const server = Bun.serve({
  hostname: "127.0.0.1",
  port: 0,
  async fetch(request) {
    const path = normalize(new URL(request.url).pathname).replace(/^\/+/, "") || "index.html";
    if (path.startsWith("..")) return new Response("not found", { status: 404 });
    const file = Bun.file(join(root, path));
    return await file.exists() ? new Response(file) : new Response("not found", { status: 404 });
  },
});
console.log(server.url.href);
