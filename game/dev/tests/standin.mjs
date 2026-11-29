// A stand-in of the few elements the tuning panel uses, and its script loaded over it, so the panel
// runs in a test with no browser.

/** An element of the stand-in page: the properties, attributes, children and listeners the panel uses.
 * Setting `value` clears `badInput`, as a browser's number box does. */
export class Element {
  constructor(tag) {
    Object.assign(this, { tagName: tag.toUpperCase(), children: [], attributes: {}, listeners: {}, textContent: '', id: '', disabled: false });
    Object.assign(this, { validity: { badInput: false }, held: '', classes: new Set() });
    this.classList = { toggle: (name, on) => (on ? this.classes.add(name) : this.classes.delete(name)) };
  }
  get value() {
    return this.held;
  }
  set value(text) {
    this.held = String(text);
    this.validity.badInput = false;
  }
  setAttribute(name, value) {
    this.attributes[name] = String(value);
  }
  getAttribute(name) {
    return this.attributes[name] ?? null;
  }
  append(...kids) {
    this.children.push(...kids);
  }
  replaceChildren(...kids) {
    this.children = kids;
  }
  addEventListener(type, listener) {
    (this.listeners[type] ??= []).push(listener);
  }
  fire(type) {
    for (const listener of this.listeners[type] ?? []) listener();
  }
  focus() {}
  /** The text of this element and everything under it. */
  text() {
    return [this.textContent, ...this.children.map(k => (k instanceof Element ? k.text() : String(k)))].join(' ');
  }
}

/** Every element under `nodes` that `keep` keeps, in document order. */
export const under = (nodes, keep) => nodes.filter(n => n instanceof Element).flatMap(n => [...(keep(n) ? [n] : []), ...under(n.children, keep)]);

/** The panel's script as a function of the page's globals, giving a view of its state. */
export const loader = source =>
  new Function('document', 'location', 'window', 'fetch', 'AbortSignal', 'setTimeout', 'clearTimeout', `'use strict';\n${source}\nreturn () => ({ revision, fields, broken, queue });`);

/** The page's elements the panel finds by id, and a document over them. */
export function page() {
  const roots = ['status', 'count', 'save', 'unsaveable', 'again', 'broken', 'types', 'commands'].map(id => Object.assign(new Element(id === 'save' || id === 'again' ? 'button' : 'div'), { id }));
  const byId = id => under(roots, n => n.id === id)[0] ?? null;
  const document = { createElement: tag => new Element(tag), getElementById: byId, activeElement: null };
  return { roots, byId, document, buttons: () => under(roots, n => n.tagName === 'BUTTON') };
}
