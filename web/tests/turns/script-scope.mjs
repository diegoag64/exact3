import { parseAst } from 'rolldown/parseAst';

const globals = new Set(`
  Array Boolean Date Error Infinity JSON Map Math NaN Number Object Promise RangeError
  RegExp Set String Symbol TypeError URL URLSearchParams WeakMap WeakSet undefined
  AbortController Blob CSS CustomEvent DOMException Element Event FormData Headers
  HTMLElement HTMLInputElement IntersectionObserver MutationObserver Node ResizeObserver
  TextDecoder TextEncoder
  addEventListener cancelAnimationFrame clearTimeout console crypto document fetch
  getComputedStyle globalThis history innerHeight innerWidth location matchMedia navigation
  performance queueMicrotask removeEventListener requestAnimationFrame scrollTo setTimeout
  structuredClone window self scrollX scrollY eval
  decodeURIComponent encodeURIComponent isFinite parseFloat parseInt
`.trim().split(/\s+/));

// The region loader evaluates one fetched function in its own lexical scope.
// Initial and later templates are evaluated in the continuation's lexical scope.
// Only the publisher's manifest and eval calls are interpreted here. This
// walks lexical scopes and does not execute code or model arbitrary eval.
// The guard exceptions follow direct calls and immutable table reads within
// the emitted script and the region files evaluated by it.
const regionPath = /^\/regions\/[a-f0-9]{64}\.js$/;

function scope(parent, variable = false) {
  const result = { parent, names: new Map() };
  result.variable = variable ? result : parent.variable;
  return result;
}

function typedGuard(test, when) {
  if (test.type !== 'BinaryExpression' || test.left.operator !== 'typeof' ||
      test.left.argument.type !== 'Identifier') return;
  if ((test.operator === '===' && (when ? test.right.value === 'function' : test.right.value === 'undefined')) ||
      (test.operator === '!==' && when && test.right.value === 'undefined')) return test.left.argument.name;
}

function cacheTag(test, tag) {
  const {left, right, operator} = test;
  return test.type === 'BinaryExpression' && operator === '===' && right.value === tag &&
    left.type === 'MemberExpression' && left.computed &&
    left.object.name === 'key' && left.property.value === 0;
}

function noMutationWrite(test) {
  return test.type === 'BinaryExpression' && test.operator === '>=' && test.right.value === 0 &&
    test.left.type === 'MemberExpression' && test.left.computed && test.left.object.name === 'writes';
}

export function inspect(html, readRegion) {
  const root = scope(null, true);
  const failed = new Set(), parsed = new Map(), loaded = new WeakMap();
  let references, mutationWrites, otherCacheTag;
  let scripts = 0, asset;

  function diagnostic(message, file = asset) {
    failed.add(file ? file + ': ' + message : message);
  }

  function delivered(path, current, kind) {
    if (!readRegion || !path) return;
    let paths = loaded.get(current);
    if (!paths) loaded.set(current, paths = new Set());
    if (paths.has(path)) return;
    paths.add(path);
    const previous = asset;
    asset = path;
    try {
      if (!parsed.has(path)) {
        const source = readRegion(path, kind);
        if (source === undefined) return diagnostic('missing region file');
        parsed.set(path, parseAst(source));
      }
      const child = scope(current, true);
      child.regionDepth = (lookup(current, 'regionDepth') ?? 0) + 1;
      visit(parsed.get(path), child);
    } catch (error) {
      diagnostic(error.message);
    } finally {
      asset = previous;
    }
  }

  function lookup(current, key) {
    for (let owner = current; owner; owner = owner.parent)
      if (owner[key] !== undefined) return owner[key];
  }

  function lookupBinding(current, name) {
    for (let owner = current; owner; owner = owner.parent)
      if (owner.names.has(name)) return owner;
  }

  function linkedEval(arg, current) {
    if (arg?.name === 'kernel' && !asset)
      delivered(lookup(current, 'regionKernel'), current, 'continuation');
    if (lookup(current, 'regionDepth') === 1 &&
        (arg?.name === 'code' || arg?.object?.name === 'regionInitial')) {
      for (const path of lookup(current, 'regionPaths') ?? []) delivered(path, current, 'template');
    }
  }

  function regionBindings(id, init, current) {
    if (id.name === 'regionPaths' && init?.type === 'ObjectExpression') {
      const paths = init.properties.map(property => property.value?.value);
      if (paths.length && paths.every(path => typeof path === 'string' && regionPath.test(path)))
        current.regionPaths = paths;
    }
    if (id.type !== 'ArrayPattern' || id.elements[0]?.name !== 'kernel' || init?.type !== 'AwaitExpression') return;
    const call = init.argument;
    if (call.callee?.object?.name !== 'Promise' || call.callee?.property?.name !== 'all') return;
    const get = call.arguments[0]?.elements?.[0];
    const path = get?.arguments?.[0]?.value;
    if (get?.callee?.name === 'get' && typeof path === 'string' && regionPath.test(path))
      current.regionKernel = path;
  }

  function declare(current, name, kind) {
    const previous = current.names.get(name);
    if (previous && (kind !== 'var' || previous !== 'var')) diagnostic('duplicate declaration ' + name);
    current.names.set(name, kind);
  }

  function guarded(node, current, name) {
    if (!name) return visit(node, current);
    const branch = scope(current);
    branch.guard = name;
    visit(node, branch);
  }

  function pattern(node, binding, current, kind) {
    if (!node) return;
    switch (node.type) {
      case 'Identifier': declare(binding, node.name, kind); break;
      case 'RestElement': pattern(node.argument, binding, current, kind); break;
      case 'AssignmentPattern':
        pattern(node.left, binding, current, kind);
        visit(node.right, current);
        break;
      case 'ArrayPattern':
        for (const child of node.elements) pattern(child, binding, current, kind);
        break;
      case 'ObjectPattern':
        for (const property of node.properties) {
          if (property.computed) visit(property.key, current);
          pattern(property.value ?? property.argument, binding, current, kind);
        }
        break;
      default: throw Error(`Unknown binding pattern ${node.type}`);
    }
  }

  function visit(node, current, target = false) {
    if (!node?.type) return;
    switch (node.type) {
      case 'Identifier':
        references.push([node.name, current, asset, true]);
        return;
      case 'UnaryExpression':
        if (node.operator !== 'typeof' || node.argument.type !== 'Identifier')
          visit(node.argument, current, node.operator === 'delete');
        return;
      case 'UpdateExpression':
        visit(node.argument, current, true);
        return;
      case 'AssignmentExpression':
      case 'AssignmentPattern':
        visit(node.left, current, true);
        visit(node.right, current);
        return;
      case 'IfStatement':
        visit(node.test, current);
        guarded(node.consequent, current, noMutationWrite(node.test) ? 'ended:writes' : typedGuard(node.test, true));
        guarded(node.alternate, current, typedGuard(node.test, false));
        return;
      case 'LogicalExpression':
        visit(node.left, current);
        guarded(node.right, current, node.operator !== '??' && typedGuard(node.left, node.operator === '&&'));
        return;
      case 'ConditionalExpression': {
        visit(node.test, current);
        guarded(node.consequent, current, node.test.name === 'members' && current.variable.regionMembers
          ? 'scopeCovered:members' : undefined);
        // scopeUse records only binding and region entries when the derive cache is absent.
        const other = node.alternate;
        if (cacheTag(node.test, 'b') && other.type === 'ConditionalExpression' && cacheTag(other.test, 'r')) {
          visit(other.test, current);
          visit(other.consequent, current);
          guarded(other.alternate, current, 'deriveCache:scopeUse');
        } else visit(other, current);
        return;
      }
      case 'CallExpression':
        if (node.callee.name === 'scopeUse' && !['b', 'r'].includes(node.arguments[0]?.value)) otherCacheTag = true;
        if (node.callee.name === 'eval') linkedEval(node.arguments[0], current);
        if (node.callee.name === 'region') {
          const members = node.arguments[5];
          const hasMembers = node.arguments.some(arg => arg.type === 'SpreadElement') ||
            !!(members && members.value !== null && members.name !== 'undefined');
          references.push(['region', current, asset, hasMembers]);
        } else {
          visit(node.callee, current, node.callee.type === 'MemberExpression');
        }
        for (const arg of node.arguments) visit(arg, current);
        return;
      case 'PrivateIdentifier': return;
      case 'FunctionDeclaration':
      case 'FunctionExpression':
      case 'ArrowFunctionExpression': {
        if (node.type === 'FunctionDeclaration') declare(current, node.id.name, 'function');
        const fn = scope(current, true);
        fn.regionMembers = node.type === 'FunctionDeclaration' && node.id.name === 'region' &&
          node.params[5]?.name === 'members';
        if (node.type === 'FunctionExpression' && node.id) fn.names.set(node.id.name, 'self');
        if (node.type !== 'ArrowFunctionExpression') fn.names.set('arguments', 'implicit');
        for (const param of node.params) pattern(param, fn, fn, 'parameter');
        visit(node.body, fn);
        return;
      }
      case 'VariableDeclaration':
        for (const {id, init} of node.declarations) {
          pattern(id, node.kind === 'var' ? current.variable : current, current, node.kind);
          if (readRegion) regionBindings(id, init, current);
          if (id.name === 'writes' && node.kind === 'const' && init?.type === 'ArrayExpression' &&
              init.elements.every(entry => entry?.type === 'UnaryExpression' &&
                entry.operator === '-' && entry.argument.value === 1)) mutationWrites.add(current);
          visit(init, current);
        }
        return;
      case 'ClassDeclaration':
      case 'ClassExpression':
        if (node.type === 'ClassDeclaration') declare(current, node.id.name, 'class');
        current = scope(current);
        if (node.id) current.names.set(node.id.name, 'self');
        visit(node.superClass, current);
        visit(node.body, current);
        return;
      case 'CatchClause':
        current = scope(current);
        pattern(node.param, current, current, 'catch');
        visit(node.body, current);
        return;
      case 'BlockStatement':
      case 'ForStatement':
      case 'SwitchStatement':
        current = scope(current);
        break;
      case 'ForInStatement':
      case 'ForOfStatement':
        current = scope(current);
        visit(node.left, current, true);
        visit(node.right, current);
        visit(node.body, current);
        return;
      case 'MemberExpression':
        if (!target && node.computed && node.object.name === 'writes')
          references.push(['writes', current, asset]);
        else visit(node.object, current);
        if (node.computed) visit(node.property, current);
        return;
      case 'Property':
      case 'PropertyDefinition':
      case 'MethodDefinition':
        if (node.computed) visit(node.key, current);
        visit(node.value, current, target);
        return;
      case 'ImportDeclaration':
        for (const specifier of node.specifiers) declare(current, specifier.local.name, 'import');
        return;
      case 'LabeledStatement': visit(node.body, current); return;
      case 'BreakStatement':
      case 'ContinueStatement':
      case 'MetaProperty':
        return;
    }
    for (const child of Object.values(node)) {
      if (Array.isArray(child)) for (const entry of child) visit(entry, current, target);
      else visit(child, current, target);
    }
  }

  for (const [, attributes, source] of html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script\s*>/gi)) {
    if (/\bsrc\s*=/i.test(attributes) || /\btype\s*=\s*["']?(?:application\/json|application\/ld\+json)/i.test(attributes)) continue;
    scripts++;
    references = [];
    mutationWrites = new Set();
    otherCacheTag = false;
    try {
      const module = /\btype\s*=\s*["']?module\b/i.test(attributes);
      visit(parseAst(source), module ? scope(root, true) : root);
    } catch (error) {
      failed.add(`script ${scripts}: ${error.message}`);
    }
    function unsafeBindings(name) {
      return new Set(references.flatMap(([reference, current, , unsafe]) =>
        reference === name && unsafe ? [lookupBinding(current, name)] : []));
    }
    const memberReaders = unsafeBindings('region'), writeTableChanges = unsafeBindings('writes');
    for (const [name, current, file] of references) {
      if (globals.has(name)) continue;
      let owner = current;
      while (owner && !owner.names.has(name) && owner.guard !== name) {
        if (!otherCacheTag && name === 'deriveCache' && owner.guard === 'deriveCache:scopeUse') break;
        // A region cannot read members when all its uses are calls without a reader.
        if (name === 'scopeCovered' && owner.guard === 'scopeCovered:members' &&
            !memberReaders.has(lookupBinding(owner, 'region'))) break;
        // The all-minus-one table must have no writes, calls or escapes.
        if (name === 'ended' && owner.guard === 'ended:writes') {
          const binding = lookupBinding(owner, 'writes');
          if (mutationWrites.has(binding) && !writeTableChanges.has(binding)) break;
        }
        owner = owner.parent;
      }
      if (!owner) diagnostic(name, file);
    }
  }
  return {scripts, errors: [...failed].sort()};
}
