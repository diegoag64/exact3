// Evaluated inside a fresh reference realm before the package evaluates.
export function installIntlRecorder(record) {
  const real = Intl;
  const constructors = new Map();
  const instances = new WeakMap();
  const bound = new WeakMap();
  const inspect = (value, depth = 0) => {
    if (value === undefined) return { type: "undefined" };
    if (value === null || typeof value === "string" || typeof value === "boolean") return value;
    if (typeof value === "number") return Number.isFinite(value) && !Object.is(value, -0) ? value : String(value);
    if (typeof value !== "object") return { type: typeof value };
    const state = instances.get(value);
    if (state) return { type: state.api, args: state.args };
    if (depth === 3) return { type: Array.isArray(value) ? "Array" : "Object" };
    if (Array.isArray(value)) return Array.from({ length: value.length }, (_, index) => {
      const property = Object.getOwnPropertyDescriptor(value, index);
      return property && "value" in property ? inspect(property.value, depth + 1) : { type: "absent or accessor" };
    });
    if (value instanceof Date) return { type: "Date", milliseconds: Date.prototype.getTime.call(value) };
    return Object.fromEntries(Object.entries(Object.getOwnPropertyDescriptors(value)).map(([key, property]) =>
      [key, "value" in property ? inspect(property.value, depth + 1) : { type: "accessor" }]));
  };
  const shape = value => {
    if (value === null) return "null";
    if (Array.isArray(value)) return { array: [...new Map(value.map(item => {
      const entry = shape(item);
      return [JSON.stringify(entry), entry];
    })).values()], length: value.length };
    if (typeof value !== "object") return typeof value;
    return instances.get(value)?.api ?? { record: Object.keys(value).map(key => [key, typeof value[key]]) };
  };
  const invoke = (api, verb, args, receiver, perform, isConstructor = false) => {
    const event = { api, verb, args: args.map(value => inspect(value)) };
    if (instances.has(receiver)) event.receiver = instances.get(receiver);
    try {
      const result = perform();
      if (isConstructor && result && typeof result === "object") {
        instances.set(result, { api, args: event.args });
      }
      record({ ...event, result: shape(result) });
      return result;
    } catch (error) {
      record({ ...event, throws: error.name });
      throw error;
    }
  };
  const wrapCall = (api, fn, receiver) => new Proxy(fn, {
    apply(target, self, args) {
      return invoke(api, "call", args, receiver ?? self, () => Reflect.apply(target, self, args));
    },
  });
  const instrument = (object, label, selected = Reflect.ownKeys(object)) => {
    for (const key of selected) {
      const property = Object.getOwnPropertyDescriptor(object, key);
      const api = label + "." + String(key);
      if (key !== "constructor" && property.configurable && typeof property.value === "function") {
        let value = wrapCall(api, property.value);
        Object.defineProperty(object, key, {
          configurable: true, enumerable: property.enumerable,
          get() { record({ api, verb: "read", result: shape(value) }); return value; },
          set(next) {
            if (this === object) value = next;
            else Object.defineProperty(this, key, { value: next, writable: true, configurable: true, enumerable: true });
          },
        });
      } else if (property.get && property.configurable) {
        Object.defineProperty(object, key, { ...property, get() {
          const read = () => Reflect.apply(property.get, this, []);
          const result = invoke(api, "read", [], this, read);
          if (typeof result !== "function") return result;
          if (!bound.has(result)) bound.set(result, wrapCall(api, result, this));
          return bound.get(result);
        } });
      }
    }
  };
  for (const key of Object.getOwnPropertyNames(real)) {
    const fn = real[key];
    if (typeof fn !== "function" || !fn.prototype) continue;
    const api = "Intl." + key;
    instrument(fn, api);
    instrument(fn.prototype, api + ".prototype");
    const proxy = new Proxy(fn, {
      construct(target, args, newTarget) {
        return invoke(api, "construct", args, undefined, () => Reflect.construct(target, args, newTarget), true);
      },
      apply(target, self, args) {
        return invoke(api, "call", args, self, () => Reflect.apply(target, self, args), true);
      },
    });
    Object.defineProperty(fn.prototype, "constructor", { value: proxy });
    constructors.set(fn, proxy);
  }
  for (const [label, prototype, methods] of [
    ["Array", Array.prototype, ["toLocaleString"]],
    ["Date", Date.prototype, ["toLocaleString", "toLocaleDateString", "toLocaleTimeString"]],
    ["Number", Number.prototype, ["toLocaleString"]],
    ["String", String.prototype, ["localeCompare", "toLocaleLowerCase", "toLocaleUpperCase"]],
    ["BigInt", BigInt.prototype, ["toLocaleString"]],
    ["TypedArray", Object.getPrototypeOf(Uint8Array.prototype), ["toLocaleString"]],
  ]) {
    instrument(prototype, label + ".prototype", methods);
  }
  const methods = new Map();
  const intl = new Proxy(real, {
    get(target, key, receiver) {
      const value = Reflect.get(target, key, receiver);
      const api = "Intl." + String(key);
      record({ api, verb: "read", result: shape(value) });
      if (constructors.has(value)) return constructors.get(value);
      if (typeof value !== "function") return value;
      if (!methods.has(value)) methods.set(value, wrapCall(api, value));
      return methods.get(value);
    },
  });
  Object.defineProperty(globalThis, "Intl", { configurable: true,
    get() { record({ api: "Intl", verb: "read", result: "object" }); return intl; },
    set(value) { Object.defineProperty(globalThis, "Intl", { value, writable: true, configurable: true }); },
  });
}
