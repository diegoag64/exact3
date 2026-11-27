// A resident checker: byte-counted requests and one JSON answer per request.
import { resolve } from 'node:path';

/** Builds the native checker, refusing a failed build. */
export async function checkerBinary(env = process.env) {
  const build = ['cargo', 'build', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--bin', 'scene-check', '--quiet'];
  const child = Bun.spawn(build, { stdout: 'inherit', stderr: 'inherit', env: { ...env, CARGO_BUILD_JOBS: env.CARGO_BUILD_JOBS ?? '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' } });
  if (await child.exited !== 0) throw new Error(`${build.join(' ')} failed; fix: build the scene checker and start again`);
  return resolve(env.CARGO_TARGET_DIR ?? 'game/target', 'debug', 'scene-check');
}

/** Encodes lengths in bytes, with `-` only for an absent rewrite value. */
export function requestBytes({ op, description = '', descriptionBytes, path = '', value = null, files = [] }) {
  if (!/^[a-z]+$/.test(op)) throw new Error('a checker verb contains lowercase letters');
  if (descriptionBytes) description = `bytes:${Buffer.from(descriptionBytes).toString('hex')}`;
  const chunks = [description, path, value, ...files.flat()].map(s => s === null ? null : Buffer.from(s));
  return Buffer.concat([Buffer.from(`${op} ${chunks.map(b => b?.length ?? '-').join(' ')}\n`), ...chunks.filter(b => b !== null), Buffer.from('\n.\n')]);
}

/** Starts a checker. A terminal error refuses pending and later requests until a new checker is started. */
export function resident(binary, options = {}) {
  const { encode = requestBytes, schedule = callback => {
    const timer = setTimeout(callback, 60_000);
    return () => clearTimeout(timer);
  } } = options;
  const child = Bun.spawn([binary, '--resident'], { stdin: 'pipe', stdout: 'pipe', stderr: 'pipe' });
  const waiting = [];
  let failure, replacement;
  const fail = error => {
    failure ??= error;
    for (const { reject, cancel } of waiting.splice(0)) { cancel(); reject(failure); }
  };
  const stderr = new Response(child.stderr).text();
  const ended = (async () => {
    try {
      const decoder = new TextDecoder('utf-8', { fatal: true });
      let held = '';
      for await (const chunk of child.stdout) {
        held += decoder.decode(chunk, { stream: true });
        for (let at = held.indexOf('\n'); at >= 0; at = held.indexOf('\n')) {
          const answer = JSON.parse(held.slice(0, at));
          held = held.slice(at + 1);
          if (!waiting.length) throw new Error('the checker answered without a request');
          if (answer.refused === 'frame') throw new Error(answer.message);
          const pending = waiting.shift();
          pending.cancel();
          pending.resolve(answer);
        }
      }
      fail(new Error(`the resident checker ended (exit ${await child.exited}, signal ${child.signalCode ?? 'none'}): ${(await stderr).trim()}; fix: start a new checker for this session`));
    } catch (error) {
      fail(error);
      child.kill();
    }
  })();
  return {
    pid: child.pid,
    restart: () => replacement ??= resident(binary, options),
    get failure() { return failure; },
    ask(request) {
      if (failure) return Promise.reject(failure);
      let bytes;
      try {
        bytes = encode(request);
      } catch (error) {
        return Promise.reject(error);
      }
      return new Promise((resolve, reject) => {
        try {
          const cancel = schedule(() => {
            fail(new Error('the resident checker request reached its timeout: restart the checker and retry'));
            child.kill();
          });
          waiting.push({ resolve, reject, cancel });
          child.stdin.write(bytes);
          child.stdin.flush();
        } catch (error) {
          fail(error);
          reject(error);
        }
      });
    },
    async close() {
      try {
        child.stdin.end();
      } catch (error) {
        fail(error);
      }
      await Promise.all([child.exited, ended, replacement?.close()]);
    },
  };
}
