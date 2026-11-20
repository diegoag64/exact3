import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';
import { parseAst } from 'rolldown/parseAst';
import { measureBytes } from './bar-driver.mjs';

const runtime = new Set(['r', 'finite', 'urlRefuse', 'urlDecode', 'urlEncode', 'routePathname', 'routeParams',
  'routeURL', 'd', 'routeTop', 'routeHrefBase', 'routeHref', 'regionTarget', 'regionDoor', 'warm', 'press']);
const state = new Set(['read', 'restore', 'edits', 'write', 'turn']);
const groupNames = ['runtime', 'route manifest', 'page bindings', 'templates', 'shared app-state code',
  'resume state', 'other routes’ templates', 'inactive regions'];
const brotli = source => source.length ? brotliCompressSync(source, { params: {
  [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 22,
} }).length : 0;

function bindingName(node) {
  if (node.type === 'Identifier') return node.name;
  if (node.type === 'ObjectPattern') return node.properties.map(prop => prop.key.name).join(',');
  throw Error(`unassigned product script binding ${node.type}`);
}

function group(name) {
  if (runtime.has(name)) return 'runtime';
  if (state.has(name)) return 'shared app-state code';
  if (name === 'render' || /^n\d+$/.test(name)) return 'page bindings';
  if (name === 'regionState' || /^s\d+$/.test(name)) return 'resume state';
  if (name === 'regionRows' || name === 'routeRows,paramNames,queryNames') return 'route manifest';
  throw Error(`unassigned product script declaration ${name}`);
}

function expressionGroup(node) {
  if (node.type === 'AssignmentExpression' && node.left.property?.name === 'onclick' &&
      node.left.object.callee?.property?.name === 'querySelector') return 'page bindings';
  if (node.type === 'CallExpression') {
    const { callee } = node;
    if (callee.name === 'press' || (callee.object?.name === 'navigation' &&
        callee.property?.name === 'addEventListener')) return 'runtime';
    if (callee.object?.name === 'Object' && callee.property?.name === 'defineProperty' &&
        node.arguments[0]?.object?.name === 'regionState') return 'resume state';
    if (callee.property?.name === 'setAttribute' && callee.object.callee?.property?.name === 'querySelector') return 'page bindings';
  }
  throw Error(`unassigned product script expression ${node.type}`);
}

export function productSpans(source) {
  const program = parseAst(source);
  const fn = program.body[0]?.expression?.callee;
  if (program.body.length !== 1 || fn?.type !== 'ArrowFunctionExpression' || fn.body.type !== 'BlockStatement')
    throw Error('product script needs one classifiable activation body');
  const groups = Object.fromEntries(groupNames.map(name => [name, []]));
  let cursor = 0;
  const take = (name, start, end) => {
    if (start < cursor || end <= start || end > source.length) throw Error('overlapping product script spans');
    if (start > cursor) {
      const glue = source.slice(cursor, start);
      groups.runtime.push({ source: glue, bytes: Buffer.byteLength(glue) });
    }
    const body = source.slice(start, end);
    groups[name].push({ source: body, bytes: Buffer.byteLength(body) });
    cursor = end;
  };
  for (const statement of fn.body.body) {
    if (statement.type === 'VariableDeclaration') {
      for (const declaration of statement.declarations)
        take(group(bindingName(declaration.id)), declaration.start, declaration.end);
    } else if (statement.type === 'FunctionDeclaration') {
      take(group(statement.id.name), statement.start, statement.end);
    } else if (statement.type === 'ExpressionStatement') {
      take(expressionGroup(statement.expression), statement.start, statement.end);
    } else throw Error(`unassigned product script statement ${statement.type}`);
  }
  take('runtime', cursor, source.length);
  return groups;
}

if (import.meta.main) {
  const [site, readingFile, output] = process.argv.slice(2);
  if (!site || !readingFile || !output) throw Error('Pass the fixture publication, completed bar reading and output path');
  const bar = await Bun.file(readingFile).json();
  const receipt = bar.bytes.find(row => row.route === 'product');
  if (!receipt?.files.length) throw Error('missing product closure receipt');
  const files = new Map(receipt.files.map(file => [file, readFileSync(resolve(site, file))]));
  const document = receipt.files[0];
  const bodies = [...files.get(document).toString().matchAll(/<script>([\s\S]*?)<\/script>/g)].map(match => match[1]);
  if (bodies.length !== 1) throw Error('product needs one inline activation body');
  const publication = measureBytes(files, receipt.files);
  const source = bodies[0];
  if (JSON.stringify(publication) !== JSON.stringify(Object.fromEntries(Object.keys(publication).map(key => [key, receipt[key]]))) ||
      Buffer.byteLength(source) !== receipt.script || brotli(source) !== receipt.script_brotli) {
    throw Error('product eager closure does not match the recorded script; rerun the bar against this publication');
  }
  const groups = Object.entries(productSpans(source)).map(([use, pieces]) => ({
    use, raw: pieces.reduce((n, piece) => n + piece.bytes, 0), isolated_brotli: brotli(pieces.map(piece => piece.source).join('')),
  }));
  const total = { raw: receipt.script, brotli: receipt.script_brotli };
  if (groups.reduce((n, row) => n + row.raw, 0) !== total.raw) throw Error('incomplete product byte coverage');
  const timings = bar.readings.filter(row => row.route === 'product').map(row => ({
    profile: row.profile, parse_ms: row.samples.map(sample => sample.parse_ms),
    evaluation_ms: row.samples.map(sample => sample.evaluation_ms),
  }));
  if (timings.length !== 2 || timings.some(row => row.parse_ms.length !== 5 || row.evaluation_ms.length !== 5))
    throw Error('missing product parse and evaluation readings');
  const result = { document, total, groups, timings };
  writeFileSync(output, JSON.stringify(result, null, 2));
  console.info(JSON.stringify(result));
}
