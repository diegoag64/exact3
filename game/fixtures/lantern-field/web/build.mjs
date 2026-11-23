import { $ } from "bun";
import { mkdir, cp, readFile, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const game = join(here, "../../../");
const dist = join(here, "dist");

await $`bun ${join(game, "web/build.mjs")}`.quiet();
await mkdir(dist, { recursive: true });
await cp(join(game, "web/dist"), dist, { recursive: true, force: true });
const toolchain = "nightly-2026-08-21";
const target = join(game, `target/lantern-web-${toolchain}`);
const build = Bun.spawn(
  [
    "cargo", "build", "--quiet", "--release", "--locked",
    "--manifest-path", join(game, "Cargo.toml"), "-p", "exact-game-lantern-field",
    "--target", "wasm32-unknown-unknown", "-Zbuild-std=std,panic_abort",
    "-Zbuild-std-features=optimize_for_size",
  ],
  {
    cwd: join(game, ".."),
    stdout: "inherit",
    stderr: "inherit",
    env: {
      ...Bun.env,
      RUSTUP_TOOLCHAIN: toolchain,
      CARGO_BUILD_JOBS: "4",
      CARGO_TARGET_DIR: target,
      CARGO_PROFILE_RELEASE_STRIP: "debuginfo",
      CARGO_PROFILE_RELEASE_OPT_LEVEL: "z",
      CARGO_ENCODED_RUSTFLAGS: [
        `--remap-path-prefix=${join(game, "..")}=/src`,
        "-Zunstable-options",
        "-Cpanic=immediate-abort",
        "-Zlocation-detail=none",
      ].join("\x1f"),
    },
  },
);
if (await build.exited !== 0) throw Error("Lantern Field wasm build failed");
await $`wasm-tools strip -o ${join(dist, "fixture.wasm")} ${join(target, "wasm32-unknown-unknown/release/exact_game_lantern_field.wasm")}`;

let schema = await readFile(join(dist, "schema.mjs"), "utf8");
schema = schema.replace(
  /export const argumentsShape = .*?;\n/,
  `export const argumentsShape = {record:[["paused",'Bool'],["moths",'U16'],["field_scale",'U16'],["seeded",{variants:[[0,"None",[]],[1,"LanternNeverBurns",[]],[2,"KeeperCannotRelight",[]],[3,"MothIgnoresBell",[]],[4,"SaveDiverges",[]],[5,"ReplayDiverges",[]],[6,"ChanceOutsideWorld",[]]]}]]};\n`,
).replace(/export const seed = .*?;\n/, "export const seed = 7348957n;\n");
await writeFile(join(dist, "schema.mjs"), schema);

let worker = await readFile(join(dist, "worker.mjs"), "utf8");
worker = worker.replace(
  /encode\(\{ bodies:.*?\}, argumentsShape\)/,
  `encode({ paused: false, moths: options.moths ?? 240, field_scale: options.fieldScale ?? 1, seeded: { name: 'None' } }, argumentsShape)`,
);
await writeFile(join(dist, "worker.mjs"), worker);

let host = await readFile(join(dist, "host.mjs"), "utf8");
host = host.replace(
  /const keys = \{.*?\};/,
  `const keys = { ArrowRight: 'right', KeyD: 'right', ArrowLeft: 'left', KeyA: 'left', ArrowUp: 'up', KeyW: 'up', ArrowDown: 'down', KeyS: 'down', Space: 'ring' };`,
);
await writeFile(join(dist, "host.mjs"), host);
await cp(join(here, "index.html"), join(dist, "index.html"), { force: true });
await cp(join(here, "browser-check.mjs"), join(dist, "browser-check.mjs"), { force: true });

const raw = (await Bun.file(join(dist, "fixture.wasm")).arrayBuffer()).byteLength;
const compressed = join(dist, "fixture.wasm.br");
await $`brotli -f -q 11 -o ${compressed} ${join(dist, "fixture.wasm")}`;
const brotli = (await Bun.file(compressed).arrayBuffer()).byteLength;
console.log(JSON.stringify({ raw, brotli, dist }));
