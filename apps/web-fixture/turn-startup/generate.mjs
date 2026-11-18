import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';

const source = readFileSync(new URL('../turn/app.contract', import.meta.url), 'utf8');
const sizes = [8, 64];

function replaceOnce(text, anchor, replacement) {
  if (text.split(anchor).length !== 2) throw Error(`turn fixture requires exactly one ${anchor.trim()}`);
  return text.replace(anchor, replacement);
}

for (const size of sizes) {
  const dir = new URL(`./${size}/`, import.meta.url);
  mkdirSync(dir, { recursive: true });
  const rows = Array.from({ length: size }, (_, i) => [
    '              column',
    `                button press=increment testId="activation-${i}"`,
    '                  text `${count}`',
  ].join('\n')).join('\n');

  let fixture = replaceOnce(source, 'range(n).map', 'range(count >= 0 ? n : count).map');
  fixture = replaceOnce(fixture, '  action add\n',
    '  action refuse\n    count = -1\n  action add\n');
  fixture = replaceOnce(fixture, '      button press=add',
    '      button press=refuse testId="refuse"\n        text "Refuse"\n      button press=add');
  // Append after the existing branches so both sizes preserve their plan identities.
  const searchEnd = '              text found.join(",") testId="found"\n';
  fixture = replaceOnce(fixture, searchEnd, `${searchEnd}            if e.name == "home"\n${rows}\n`);

  const name = `Turn start-up ${size}`;
  const manifest = { name, app: { id: `dev.exact.web.turn-startup-${size}`, name } };
  writeFileSync(new URL('app.contract', dir), fixture);
  writeFileSync(new URL('app.json', dir), JSON.stringify(manifest) + '\n');
}
