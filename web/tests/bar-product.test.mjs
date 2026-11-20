import { expect, test } from 'bun:test';
import { productSpans } from './bar-product.mjs';

test('product script has a complete byte partition and refuses an unclassified template', () => {
  const source = '(()=>{const r=document.currentScript.parentElement,regionState={slots:[],entry:"💡"};let s0=0;function render(){}\n})();';
  const groups = productSpans(source);
  expect(Object.values(groups).flat().map(piece => piece.bytes).reduce((n, bytes) => n+bytes, 0)).toBe(Buffer.byteLength(source));
  expect(groups['resume state'].map(piece => piece.source).join('')).toContain('💡');
  expect(groups['page bindings'].map(piece => piece.source).join('')).toContain('function render(){}');
  const seeded = source.replace('let s0=0;', 'let s0=0;function otherRouteTemplate(){return document.createElement("main")}');
  expect(() => productSpans(seeded)).toThrow('unassigned product script declaration otherRouteTemplate');
  console.info('product-script seed refused: an added other-route template has no eager byte owner');
});
