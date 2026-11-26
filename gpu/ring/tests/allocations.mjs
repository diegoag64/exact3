import { parseAst } from 'rolldown/parseAst';

// The check copy counts explicit objects, arrays, views, closures and allocating
// collection/Promise operations. Platform objects returned by WebGPU are apart.
export function countAllocations(source) {
  const edits = [];
  function visit(node, parent) {
    if (!node || typeof node !== 'object') return;
    const kind = ['ObjectExpression', 'ArrayExpression', 'NewExpression', 'ArrowFunctionExpression', 'FunctionExpression'].includes(node.type) ? node.type
      : node.type === 'CallExpression' && node.callee.type === 'MemberExpression' && ['slice', 'subarray', 'map', 'filter', 'then', 'finally'].includes(node.callee.property.name) ? node.callee.property.name : null;
    if (kind && !(node.type === 'FunctionExpression' && (parent?.type === 'MethodDefinition' || parent?.method))) {
      edits.push([node.start, `(globalThis.ringAllocation?.('${kind}'),`]);
      edits.push([node.end, ')']);
    }
    for (const value of Object.values(node)) {
      if (Array.isArray(value)) value.forEach(child => visit(child, node));
      else if (value && typeof value === 'object') visit(value, node);
    }
  }
  visit(parseAst(source));
  edits.sort((a, b) => b[0] - a[0]);
  for (const [at, text] of edits) source = source.slice(0, at) + text + source.slice(at);
  return source;
}
