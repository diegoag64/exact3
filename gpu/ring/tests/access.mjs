// Only the test copy exposes private state. Production keeps native private fields.
export function testSource(source) {
  source = source.replace('class FrameReader {', 'export class FrameReader {').replace('Object.freeze(FrameReader.prototype);', '').replace('Object.freeze(FrameReader);', '');
  source = source.replace(/^  #(\w+)(\([^\n]*?\))\s*\{/gm, '  #$1 = function$2 {');
  const names = [...new Set(source.match(/#\w+/g))].map(name => name.slice(1));
  const get = names.map(name => `case '${name}': value = device.#${name}; break;`).join('\n');
  const set = names.map(name => `case '${name}': device.#${name} = typeof value === 'function' ? value.bind(device) : value; return true;`).join('\n');
  return `let access; export const testAccess = device => access(device);\n${source.replace('  // Test seam.', `  static { access = device => {
    const proxy = new Proxy(device, {
      get(target, key) { let value; switch(key) { ${get} default: value = Reflect.get(target, key); }
        return typeof value === 'function' ? value.bind(device) : value; },
      set(target, key, value) { switch(key) { ${set} default: return Reflect.set(target, key, value); } }
    }); return proxy;
  }; }
  // Test seam.`)}`;
}
