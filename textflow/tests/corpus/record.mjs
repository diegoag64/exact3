// Re-record Chrome's line starts and dictionary-script word boundaries in
// breaks.txt. Width zero exposes every break opportunity without a font fit.
// The stored WebKit and Firefox answers remain independent corpus oracles.
//
//   bun textflow/tests/corpus/record.mjs [chrome]
//
// Browser launch and protocol ownership belong to tools/browser (hourly only).
// Corpus licence: MIT, © Pretext contributors.
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { cdpBrowser, pollUntil } from '../../../tools/browser/launch.mjs';

const here = fileURLToPath(new URL('.', import.meta.url));
const out = join(here, 'breaks.txt');
const ENGINES = ['chrome', 'webkit', 'firefox'];
// A line beginning `= <engine> =` repeats Chrome's corresponding answer.
function load() {
  const corpora = [], versions = {};
  for (const line of readFileSync(out, 'utf8').split('\n')) {
    if (line.startsWith('# engine ')) {
      const [name, ...version] = line.slice(9).split(' ');
      versions[name] = version.join(' ');
    } else if (line.startsWith('#') || !line) {
      continue;
    } else if (line.startsWith('@ ')) {
      const [id, lang, dir, ...font] = line.slice(2).split(' ');
      corpora.push({ id, lang, dir, font: font.join(' '), paragraphs: [] });
    } else if (line.startsWith('= ')) {
      const [key, ...offsets] = line.slice(2).split(' ');
      const data = corpora.at(-1).paragraphs.at(-1).data;
      data[key] = offsets[0] === '=' ? data[key.replace(/^\w+/, 'chrome')] : offsets.filter(Boolean).map(Number);
    } else {
      corpora.at(-1).paragraphs.push({ text: line, data: {} });
    }
  }
  return { corpora, versions };
}

// Runs in the page: per paragraph, the UTF-8 byte offset of the first
// non-collapsible character of every line after the first, and its SA words.
function measure(corpora) {
  const collapsible = /[ \t\n\r\f]/;
  const complex = /[\p{sc=Thai}\p{sc=Lao}\p{sc=Khmer}\p{sc=Myanmar}\p{sc=Tai_Tham}\p{sc=Tai_Viet}\p{sc=New_Tai_Lue}]/u;
  const segmenter = new Intl.Segmenter(undefined, { granularity: 'word' });
  const utf8 = (text, i) => new TextEncoder().encode(text.slice(0, i)).length;
  return corpora.map(c => c.paragraphs.map(text => {
    const words = [...segmenter.segment(text)].map(s => s.index)
      .filter(i => i > 0 && complex.test(text[i - 1]) && complex.test(text[i])).map(i => utf8(text, i));
    const div = document.createElement('div');
    div.lang = c.lang;
    div.dir = c.dir;
    div.style.cssText = `width:0;font:${c.font};line-height:4;white-space:normal;overflow-wrap:normal;word-break:normal;line-break:auto`;
    div.textContent = text;
    document.body.append(div);
    const node = div.firstChild;
    const range = document.createRange();
    const half = parseFloat(getComputedStyle(div).lineHeight) / 2;
    const starts = [];
    let top = -Infinity;
    let bytes = 0;
    for (let i = 0; i < text.length;) {
      const cp = text.codePointAt(i);
      const n = cp > 0xffff ? 2 : 1;
      if (!collapsible.test(text[i])) {
        range.setStart(node, i);
        range.setEnd(node, i + n);
        // After a taken soft hyphen, the first rect is the generated hyphen's.
        const rects = range.getClientRects();
        const rect = rects[rects.length - 1];
        if (rect && rect.top > top + half) {
          if (top !== -Infinity) starts.push(bytes);
          top = rect.top;
        }
      }
      bytes += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
      i += n;
    }
    div.remove();
    return { starts, words };
  }));
}

const args = process.argv.slice(2);
if (args.some(arg => arg !== 'chrome') || args.length > 1) {
  throw new Error('recapture supports Chrome; run without arguments or with chrome. WebKit/Firefox recapture requires platform measurement tooling (kernel/ORACLES.md)');
}
const { corpora, versions } = load();
const browser = await cdpBrowser();
try {
  const { sessionId } = await browser.page('data:text/html,<!doctype html><meta charset=utf-8><body>');
  await pollUntil(async () => {
    const ready = await browser.cdp.send('Runtime.evaluate', {
      expression: '!!document.body', returnByValue: true,
    }, sessionId);
    return ready.result?.value;
  }, Boolean);
  const data = corpora.map(c => ({ ...c, paragraphs: c.paragraphs.map(p => p.text) }));
  const result = await browser.cdp.send('Runtime.evaluate', {
    expression: `(${measure})(${JSON.stringify(data)})`, returnByValue: true,
  }, sessionId);
  if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  const paragraphs = result.result.value;
  corpora.forEach((c, i) => c.paragraphs.forEach((p, j) => {
    p.data.chrome = paragraphs[i][j].starts;
    p.data['chrome-words'] = paragraphs[i][j].words;
  }));
  const { product } = await browser.cdp.send('Browser.getVersion');
  versions.chrome = product;
  console.log(`${product}: ${paragraphs.flat().reduce((n, p) => n + p.starts.length, 0)} line starts, `
    + `${paragraphs.flat().reduce((n, p) => n + p.words.length, 0)} SA word boundaries`);
  let text = `# Line starts at width 0 (UTF-8 byte offsets) per engine, recorded by record.mjs,\n`
    + `# and each engine's Intl.Segmenter SA word boundaries ("<engine>-words").\n`
    + `# Corpus excerpts (MIT, © Pretext contributors).\n`;
  for (const engine of ENGINES) if (versions[engine]) text += `# engine ${engine} ${versions[engine]}\n`;
  for (const c of corpora) {
    text += `@ ${c.id} ${c.lang} ${c.dir} ${c.font}\n`;
    for (const p of c.paragraphs) {
      text += `${p.text}\n`;
      for (const engine of ENGINES) {
        for (const key of [engine, `${engine}-words`]) {
          const offsets = p.data[key], chromes = p.data[key.replace(/^\w+/, 'chrome')];
          if (!offsets) continue;
          const same = engine !== 'chrome' && chromes && offsets.join() === chromes.join();
          text += `= ${key} ${same ? '=' : offsets.join(' ')}`.trimEnd() + '\n';
        }
      }
    }
  }
  writeFileSync(out, text);
} finally {
  await browser.close();
}
