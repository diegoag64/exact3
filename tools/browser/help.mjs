/** A flag's spec is its name, then its argument if it takes one (`--port <n>`); one row may hold
 * several, joined by " · ". */
const specs = (row) => row.split(' · ');

const name = (spec) => spec.split(' ')[0];

const takesValue = (spec) => spec.includes(' ');

/** Whether the argument after a flag that takes a value is none: absent, or another flag (`--archive --unsigned`).
 * A negative number is a value. */
export const missingValue = (arg) => arg === undefined || /^-[^\d.]/.test(arg);

export const HELP = {
  "serve": {
    "line": "serve a built site, as a static host would (npm start)",
    "usage": "bun host/web/serve.mjs [<dir> | --origin <dir> | --publication <dir>] [--port <n>] [--lan]",
    "flags": [
      [
        "--port <n>",
        "listen on <n> (default: PORT from the environment, else 8765)"
      ],
      [
        "--origin <dir>",
        "serve the published directory origin"
      ],
      [
        "--publication <dir>",
        "serve a static web build with its adjacent build envelope and recorded policies"
      ],
      [
        "--lan",
        "bind every interface, so another device on this network opens it"
      ]
    ],
    "internal": [
      "--loopback"
    ],
    "body": "Serves a web build. Unknown paths return 404; authored routes use their declared rendering mode.",
    "example": "bun host/web/serve.mjs target/hello-web"
  }
};

export function helpText(verb, { all = false } = {}) {
  const entry = HELP[verb];
  if (!entry) return null;
  const rows = all ? [...entry.flags, ...(entry.more ?? [])] : entry.flags;
  const width = Math.min(22, Math.max(0, ...rows.map(([row]) => row.length)));
  const flags = rows.map(([row, what]) => `  ${row.padEnd(width)}  ${what}`).join('\n');
  const body = all && entry.bodyAll ? `${entry.body}\n${entry.bodyAll}` : entry.body;
  const hidden = (entry.more ?? []).flatMap(([row]) => specs(row).map(name));
  const more = !all && (hidden.length || entry.bodyAll)
    ? [`More     bun exact.mjs ${verb} --help all: every flag (${hidden.slice(0, 4).join(', ')}${hidden.length > 4 ? ' …' : ''}), the ports`]
    : [];
  return [entry.usage, `  ${entry.line}`, '', ...(flags ? [flags, ''] : []), body, ...(verb === 'agent' && all ? [driverCapabilities()] : []), `Example  ${entry.example}`, ...more].filter((line) => !all || line !== '').join('\n');
}

/** The flags a verb's help documents, `--help all`'s included. */
const documented = (verb) => [...HELP[verb].flags, ...(HELP[verb].more ?? [])];

/** Every flag a verb's script takes, documented or not, by name: whether it takes a value. */
export const knownFlags = (verb) => new Map([...documented(verb).flatMap(([row]) => specs(row)), ...(HELP[verb].internal ?? [])].map((spec) => [name(spec), takesValue(spec)]));

/** A dispatched script's first call. `--help`/`-h` prints `verb`'s help and exits 0; a flag the
 * verb's script does not take is refused with the ones it does, and one that takes a value is refused
 * when the value is absent or another flag (`missingValue`), exit 2: a script reading `args[i + 1]`
 * would take the next flag, or nothing and so its default. A value in brackets (`--login [hidden]`)
 * is optional. With `parsed`, `argv` is what the script's own parser left, so every flag still in it
 * is unknown (agent.mjs). */
export function guardFlags(verb, argv, { parsed = false, say = console.log, fail = console.error, exit = process.exit } = {}) {
  if (argv.includes('--help') || argv.includes('-h')) { say(helpText(verb, { all: argv.includes('all') })); return exit(0); }
  const known = knownFlags(verb), valued = new Map([...documented(verb).flatMap(([row]) => specs(row)), ...(HELP[verb].internal ?? [])].filter(takesValue).map((spec) => [name(spec), spec]));
  const unknown = [], valueless = [];
  for (let i = 0; i < argv.length; i++) {
    if (!/^-[^\d.]/.test(argv[i])) continue; // a positional, or a negative number
    if (!parsed && known.has(argv[i])) {
      if (!known.get(argv[i])) continue;
      if (!missingValue(argv[i + 1])) i++;
      else if (!valued.get(argv[i]).includes(' [')) valueless.push(valued.get(argv[i]));
      continue;
    }
    unknown.push(argv[i]);
  }
  if (!unknown.length && !valueless.length) return argv;
  if (valueless.length) fail(`${verb}: ${valueless.map((spec) => `${name(spec)} needs a value (${spec})`).join('; ')}`);
  const takes = documented(verb).flatMap(([row]) => specs(row).map(name)).join(', ');
  if (unknown.length) fail(`${verb}: unknown flag ${unknown.join(', ')}. ${takes ? `It takes ${takes} (--help says what each takes and does).` : 'It takes no flags.'}`);
  return exit(2);
}

/** Host differences for the shared driver operations. */
export function driverCapabilities() {
  return `Capabilities: tree/layout/state/logs, tap/type/pick/clock/prefer/faults and screenshots: all hosts.
reload (interactive): web; reload (authored tests): all. Resize: web/macOS/Linux. Close: web/macOS. iOS touch: --touch platform.`;
}
