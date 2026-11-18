const kinds = ['checkbox', 'switch', 'select', 'range', 'text'];
const placements = ['plain', 'for', 'list', 'virtual', 'conditional'];
const gates = ['open', 'disabled', 'fieldset', 'inert'];
const edges = [
  ['decimal', '0', '1', '0.01', 0.84, 0.16],
  ['any', '-1', '1', 'any', 0.125, -0.25],
  ['invalid', 'bad', 'bad', 'bad', 3, 8],
  ['reversed', '8', '2', '0', 8, 2],
  ['tiny', '0.0000000001', '2', '1', 1, 1.5],
  ['tiny-span', '0.0000000001', '0.0000000004', '0.0000000001', 0, 1],
  ['huge', '-1e100', '1e100', '1e99', 0, 1e99],
  ['hex', '0', '100', '0x10', 0, 20],
];
const initial = { checkbox: false, switch: false, select: 'b', text: 'Beta' };
const written = { checkbox: true, switch: true, select: 'a', text: 'Write' };
const readerChoices = kind => kind === 'text' ? ['input', 'none'] : ['both', 'input', 'change', 'none'];

export function fixtures() {
  const result = [];
  function add(kind, placement, gate, reader, options = {}) {
    const {edge = edges[0], routed = false, siblings = 1} = options;
    const id = [kind, placement, gate, reader, kind === 'range' ? edge[0] : null,
      routed ? 'routed' : null, siblings === 1 ? null : siblings].filter(Boolean).join('-');
    result.push({ id, kind, placement, gate, reader, routed, siblings, edge });
  }
  for (const kind of kinds) {
    const readers = readerChoices(kind);
    // Open placements expose the host operations. Rotating the readers across
    // gated placements also tests admission without multiplying the browser runs.
    for (const [i, placement] of placements.entries()) {
      if (kind === 'text' && !['plain', 'list', 'virtual'].includes(placement)) continue;
      add(kind, placement, 'open', readers[i % readers.length]);
      add(kind, placement, 'open', 'none', {routed: placement === 'conditional'});
      for (const [j, gate] of gates.slice(1).entries()) {
        add(kind, placement, gate, readers[(i + j) % readers.length]);
      }
    }
    for (const siblings of [8, 64]) {
      add(kind, 'plain', 'open', 'none', {siblings});
      add(kind, 'plain', 'open', readers[0], {siblings});
    }
    for (const reader of [readers[0], 'none']) add(kind, 'list-static', 'open', reader);
    if (kind === 'select') add(kind, 'conditional', 'open', 'both', {routed:true});
  }
  for (const edge of edges.slice(1)) {
    for (const reader of ['input', 'none']) add('range', 'plain', 'open', reader, {edge});
  }
  for (const siblings of [8, 64]) {
    add('range', 'plain', 'open', 'input', {siblings, edge:edges.find(edge => edge[0] === 'tiny')});
  }
  return result.filter((fixture, i) => result.findIndex(f => f.id === fixture.id) === i);
}

const literal = value => typeof value === 'number' && Math.abs(value) >= 1e21
  ? value.toExponential().replace('e+', 'e') : JSON.stringify(value);
export const isMark = kind => kind === 'checkbox' || kind === 'switch';

export function contract(f, state = {}) {
  const {kind, gate, reader, placement, edge, routed, siblings} = f;
  const mark = isMark(kind);
  const property = mark ? 'checked' : 'value';
  const attr = mark ? `type="checkbox"${kind === 'switch' ? ' role="switch"' : ''}`
    : kind === 'range' ? `type="range" min="${edge[1]}" max="${edge[2]}" step="${edge[3]}"` : '';
  const start = kind === 'range' ? edge[4] : initial[kind];
  const write = kind === 'range' ? edge[5] : written[kind];
  const type = mark ? 'bool' : kind === 'range' ? 'number' : 'string';
  const input = reader === 'both' || reader === 'input';
  const change = reader === 'both' || reader === 'change';
  const target = [
    `${kind === 'select' ? 'select' : 'input'} ${attr} ${property}=value${gate === 'disabled' ? ' disabled=true' : ''}${input ? ' input=edit' : ''}${change ? ' change=observe' : ''} aria-label="Target" testId="target"`,
    ...(kind === 'select' ? ['  option "Alpha" value="a"', '  option "Beta" value="b"', '  option "Gamma" value="c"', '  option "Disabled" value="d" disabled=true'] : []),
  ];
  const inside = [
    ...target,
    'text `${count}` testId="count"',
    // Keep a constant checkbox next to the numeric text. Larger workloads keep
    // the same shape and add siblings without adding subscriptions.
    ...Array.from({length: siblings}, (_, i) => `input type="checkbox" checked=true aria-label="Constant" testId="constant-${i}"`),
    'text `${seen}` testId="seen"',
  ];
  const indent = rows => rows.map(row => '  ' + row);
  let content = inside;
  if (placement === 'conditional') content = ['if shown == 1', ...indent(inside)];
  if (placement === 'for') content = ['for row in [0] key=row', '  column', ...indent(indent(inside))];
  if (placement === 'list-static') {
    content = ['list virtualized=false appearance="none"', ...indent(inside)];
  }
  if (placement === 'list') {
    content = ['list virtualized=false appearance="none"', '  for row in [0] key=row',
      '    column', ...indent(indent(indent(inside)))];
  }
  if (placement === 'virtual') {
    content = ['list virtualized=true estimated-item-height=160 height=240 overflow-y="auto"',
      '  for row in [0] key=row', '    column height=160', ...indent(indent(indent(inside)))];
  }
  if (gate === 'fieldset' || gate === 'inert') {
    content = [`column testId="gate"${gate === 'inert' ? ' inert=true' : ''}`, ...indent(content)];
  }
  if (routed) content = ['if top(nav).name == "home"', ...indent(content)];
  return [
    ...(routed ? ['routes nav', '  home "/"', '    away "/away"'] : []),
    'component App',
    `  state value = ${literal(state.value ?? start)}`,
    `  state count = ${state.count ?? 0}`,
    `  state seen = ${literal(state.seen ?? start)}`,
    `  state shown = ${state.shown ?? 1}`,
    '  state divisor = 0',
    `  action edit(v: ${type})`, '    value = v',
    `  action observe(v: ${type})`, reader === 'both' ? '    seen = v' : '    value = v',
    '  action write', `    value = ${literal(write)}`,
    '  action bump', '    count = count + 1',
    '  action refuse', ...(kind === 'text' ? [] : [`    value = ${literal(write)}`]), '    count = 1 / divisor',
    '  action toggle', '    shown = 1 - shown',
    '  view', '    column',
    ...indent(indent(indent(content))),
    '      text `${value}` testId="accepted"',
    '      text `${shown}` testId="bound"',
    '      button press=write testId="write"', '        text "Write"',
    '      button press=bump testId="bump"', '        text "Count"',
    '      button press=refuse testId="refuse"', '        text "Refuse"',
    ...(placement === 'conditional' ? ['      button press=toggle testId="toggle"', '        text "Toggle"'] : []),
    ...(routed ? ['      link href="/away" testId="away"', '        text "Away"'] : []),
  ].join('\n') + '\n';
}

const keyboard = ['Space', 'Enter', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End', 'Escape'];
export const keys = new Set([...keyboard, 'g']);

export function* sequences(f, extra) {
  const steps = ['down', 'move', 'up', 'cancel', ...keyboard, 'input', 'change',
    'focus', 'blur', 'write', 'bump', 'refuse'];
  if (f.kind === 'select' || f.kind === 'text') steps.push('g');
  if (f.placement === 'conditional') steps.push('toggle');
  if (f.routed) steps.push('away', 'back');
  for (const step of steps) yield [`single:${step}`, [step]];
  const heads = ['down', 'input', 'change', 'Escape', 'focus', 'write', 'refuse'];
  const tails = ['move', 'up', 'cancel', 'input', 'change', 'bump', 'write', 'refuse'];
  if (f.routed) { heads.push('away'); tails.push('away', 'back'); }
  // Rotate pairs across fixtures. All pairs run on the open, plain rows.
  for (const [i, a] of heads.entries()) for (const [j, b] of tails.entries()) {
    const law = f.siblings > 1 && ['input', 'change'].includes(a) && ['bump', 'write', 'refuse'].includes(b);
    if ((f.placement !== 'plain' || f.gate !== 'open' || f.siblings > 1) && (i + 3 * j) % 5 !== 0 &&
        !law && !(f.routed && (a === 'away' || b === 'back'))) continue;
    yield [`pair:${a}:${b}`, [a, b]];
  }
  // Cross interruption with the gesture that follows rather than embedding a
  // particular control's reproduction sequence.
  for (const a of ['down', 'input']) for (const b of ['cancel', 'blur', 'Escape']) {
    for (const c of ['ArrowRight', 'End', 'change']) {
      if (f.gate === 'open' && (f.placement === 'plain' || f.routed)) yield [`interrupt:${a}:${b}:${c}`, [a,b,c]];
    }
  }
  if (f.gate === 'open' && f.placement === 'plain' && f.siblings === 1) {
    for (const middle of ['move', 'input']) for (const end of ['up', 'cancel', 'blur']) {
      yield [`drag:${middle}:${end}`, ['down', middle, end]];
    }
  }
  if (f.placement === 'conditional' && f.gate === 'open') {
    yield ['pair:down:toggle', ['down', 'toggle']];
  }
  if (f.kind === 'text' && f.gate === 'open') {
    yield ['pair:g:write', ['g', 'write']];
    yield ['repeat:write:g:write', ['write', 'g', 'write']];
  }
  for (let seed = 0; seed < extra; seed++) {
    let word = (0x9e3779b9 ^ Math.imul(seed + 1, 0x85ebca6b)) >>> 0;
    const next = () => {
      word ^= word << 13;
      word ^= word >>> 17;
      word ^= word << 5;
      return word >>> 0;
    };
    yield [`seed:${seed}`, Array.from({length: 1 + seed % 6}, () => steps[next() % steps.length])];
  }
}
