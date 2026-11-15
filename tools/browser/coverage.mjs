import { test as bunTest } from "bun:test";

/** Whether a missing prerequisite fails rather than skips (EXACT_REQUIRED=1). */
export const required = (env = process.env) => env.EXACT_REQUIRED === '1';

const stand = (fn, test) => Object.assign(fn, { serial: fn, skip: test.skip, todo: test.todo });

/**
 * `test` when nothing is missing; otherwise a stand-in that names
 * `missing <kind>: <reason>` and skips, or under EXACT_REQUIRED fails.
 * `kind` names the prerequisite (chrome, firefox, webkit, hermes, fixture, …).
 */
export function need(kind, missing, { test = bunTest, env = process.env } = {}) {
  if (!missing) return test;
  const why = `missing ${kind}: ${missing}`;
  if (required(env)) return stand((name) => test(`${name} — ${why}`, () => { throw new Error(`${why} (EXACT_REQUIRED=1)`); }), test);
  console.warn(`SKIP: ${why}`);
  return stand((name, ...args) => test.skip(`${name} — ${why}`, ...args), test);
}
