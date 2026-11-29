"""Generate typed plan bindings from a module's shape declarations."""
import argparse
import json
from pathlib import Path
import re
import subprocess


SCALARS = {
    "number": ("f64", "number"),
    "bool": ("bool", "boolean"),
    "string": ("String", "string"),
    "unit": ("()", "(null | void)"),
}
# Binding and type names share scopes with the generated support imports.
RESERVED = set("""
as async await break const continue crate dyn else enum extern false fn for if
impl in let loop match mod move mut pub ref return self Self static struct super
trait true type unsafe use where while abstract become box do final macro override
priv typeof unsized virtual yield try gen _ case catch class debugger default delete
export extends finally function implements import instanceof interface new package
private protected public switch this throw var void with null constructor arguments
eval String Option Vec Result Binding Shape Refusal Value HostArg HostValue Host Check Entry Arguments seam f64
Realm TypedCall HostBinding Exports Array Promise arguments entries exports
""".split())


def identifier(name):
    if not re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*", name) or name in RESERVED:
        raise ValueError(f"{name!r} is unavailable as a binding identifier")
    return name


def field_name(name):
    # The prefix reserves an injective spelling for keys outside Rust's identifier grammar.
    if (not re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*", name)
            or name in {"_", "crate", "self", "Self", "super"}
            or name.startswith("field_hex_")):
        return "field_hex_" + name.encode().hex()
    return "r#" + name if name in RESERVED else name


def ts_key(key):
    return key if re.fullmatch(r"[A-Za-z_$][A-Za-z_0-9$]*", key) else json.dumps(key)


def rust_string(value):
    escaped = "".join(c if " " <= c <= "~" and c not in {'"', chr(92)}
                      else chr(92) + "u{" + format(ord(c), "x") + "}" for c in value)
    return '"' + escaped + '"'


def unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate declaration {key!r}")
        result[key] = value
    return result


def module_name(name):
    if not re.fullmatch(r"[A-Za-z0-9@][A-Za-z0-9_@:/.-]*", name):
        raise ValueError(f"invalid module specifier {name!r}")
    return name


class Contract:
    def __init__(self, data):
        self.types = module_name(data["types"])
        self.records = data["records"]
        self.exports = data["exports"]
        self.hosts = data["hosts"]
        for name, fields in self.records.items():
            identifier(name)
            if name in SCALARS or name in self.hosts:
                raise ValueError(f"duplicate type or module {name}")
            for ty in fields.values():
                self.types_of(ty)
        for name in self.records:
            if self.depth(name, set()) > 64:
                raise ValueError(f"{name}: shape exceeds 64 levels")
        modules = {self.types}
        operations = set()
        for group, host in self.hosts.items():
            identifier(group)
            module = module_name(host["module"])
            if module in modules:
                raise ValueError(f"duplicate module {module}")
            modules.add(module)
            for name, signature in host["entries"].items():
                if name in self.records:
                    raise ValueError(f"{name}: host entry conflicts with record name")
                self.signature(name, signature)
                op = signature["operation"]
                if type(op) is not int or not 0 <= op <= 0xffffffff or op in operations:
                    raise ValueError(f"{name}: operation must be a unique u32")
                operations.add(op)
        for name, signature in self.exports.items():
            self.signature(name, signature)

    def fields(self, fields):
        for name, ty in fields.items():
            identifier(name)
            if self.depth(ty, set()) > 64:
                raise ValueError(f"{name}: shape exceeds 64 levels")

    def signature(self, name, signature):
        identifier(name)
        self.fields(signature["params"])
        if self.depth(signature["answer"], set()) > 64:
            raise ValueError(f"{name}: answer shape exceeds 64 levels")
        if type(signature["async"]) is not bool:
            raise ValueError(f"{name}: async must be a boolean")

    def depth(self, ty, visiting):
        if ty in SCALARS:
            return 0
        if ty.endswith("?"):
            if ty == "unit?":
                raise ValueError(f"{ty}: optional unit cannot represent presence")
            if ty.endswith("??"):
                raise ValueError(f"{ty}: nested option cannot represent present absence")
            return 1 + self.depth(ty[:-1], visiting)
        if ty.endswith("[]"):
            return 1 + self.depth(ty[:-2], visiting)
        if ty in visiting:
            raise ValueError(f"recursive shape {ty}")
        return 1 + max((self.depth(t, visiting | {ty}) for t in self.records[ty].values()), default=0)

    def types_of(self, ty):
        if ty in SCALARS:
            return SCALARS[ty]
        if ty in self.records:
            return ty, f'import("{self.types}").{ty}'
        if ty.endswith("?"):
            rust, ts = self.types_of(ty[:-1])
            return f"Option<{rust}>", f"({ts} | null | undefined)"
        if ty.endswith("[]"):
            rust, ts = self.types_of(ty[:-2])
            return f"Vec<{rust}>", f"Array<{ts}>"
        raise ValueError(f"unknown seam type {ty!r}")

    def rust(self, ty):
        return self.types_of(ty)[0]

    def ts(self, ty):
        return self.types_of(ty)[1]

    def typescript(self, entry):
        def signature(name, sig, function):
            params = ", ".join(f"{k}: {self.ts(t)}" for k, t in sig["params"].items())
            answer = self.ts(sig["answer"])
            if sig["async"]:
                answer = f"Promise<{answer}>"
            if function:
                return f"export function {name}({params}): {answer};"
            return f"{name}: ({params}) => {answer};"

        lines = ["// Generated from the module shape declarations.", f'declare module "{self.types}" {{']
        for name, fields in self.records.items():
            lines.append(f"  export interface {name} {{")
            lines.extend(f"    {ts_key(k)}: {self.ts(t)};" for k, t in fields.items())
            lines.append("  }")
        lines.append("  export interface Exports {")
        lines.extend("    " + signature(name, sig, False) for name, sig in self.exports.items())
        lines += ["  }", "  type Check<T extends Exports> = T;",
                  f"  type Entry = Check<typeof import({json.dumps(entry)})>;", "}"]
        for host in self.hosts.values():
            lines.append(f'declare module "{host["module"]}" {{')
            lines.extend("  " + signature(name, sig, True) for name, sig in host["entries"].items())
            lines.append("}")
        return "\n".join(lines) + "\n"

    def rust_source(self):
        lines = ["// Generated from the module shape declarations.", "use exact_js_bridge::bindings as seam;", "use seam::Binding;"]
        emit = lines.append
        for name, fields in self.records.items():
            emit("#[allow(non_snake_case, non_camel_case_types)]")
            emit(f"#[derive(Debug, Clone, PartialEq)] pub struct {name} {{")
            for key, ty in fields.items():
                emit(f"pub {field_name(key)}: {self.rust(ty)},")
            emit("}")
            emit(f"impl seam::Binding for {name} {{")
            emit("fn shape() -> seam::Shape { seam::Shape::Record(vec![")
            for key, ty in fields.items():
                emit(f'({rust_string(key)}.into(), <{self.rust(ty)}>::shape()),')
            emit("]) }")
            emit("fn into_plan(self) -> Result<seam::Value, seam::Refusal> { Ok(seam::Value::record(vec![")
            for key in fields:
                emit(f"self.{field_name(key)}.into_plan()?,")
            emit("])) }")
            emit("fn from_plan(value: &seam::Value) -> Result<Self, seam::Refusal> {")
            emit(f'let seam::Value::Record(fields) = value else {{ return Err(seam::mismatch("{name}")); }};')
            emit(f'if fields.len() != {len(fields)} {{ return Err(seam::mismatch("{name}")); }}')
            emit("Ok(Self {")
            for i, (key, ty) in enumerate(fields.items()):
                emit(f"{field_name(key)}: <{self.rust(ty)}>::from_plan(&fields[{i}])?,")
            emit("}) } }")

        emit("#[allow(non_snake_case)] pub mod exports { use super::*;")
        for name, sig in self.exports.items():
            params, answer = sig["params"], self.rust(sig["answer"])
            # Prefix internal parameter names so app argument names can never shadow them.
            args = ", ".join(f"arg_{k}: {self.rust(t)}" for k, t in params.items())
            emit(f"pub fn {name}(realm: &mut seam::Realm, host: &mut dyn seam::Host, {args}) -> seam::TypedCall<{answer}> {{")
            for key in params:
                emit(f"let arg_{key} = match arg_{key}.into_plan() {{ Ok(v) => v,")
                emit("Err(e) => return seam::TypedCall::Settled(Err(e.into())), };")
            values = ", ".join(f"arg_{k}" for k in params)
            shapes = ", ".join(f"<{self.rust(t)}>::shape()" for t in params.values())
            emit(f'seam::call(realm, "{name}", &[{values}], &[{shapes}], host) }}')
        emit("}")

        bindings = []
        for group, host in self.hosts.items():
            emit(f"#[allow(non_snake_case)] pub mod {group} {{ use super::*;")
            for name, sig in host["entries"].items():
                params, answer = sig["params"], self.rust(sig["answer"])
                asynchronous = str(sig["async"]).lower()
                shapes = ", ".join(f'("{k}", <{self.rust(t)}>::shape())' for k, t in params.items())
                bindings.append(f'seam::HostBinding {{ module: "{host["module"]}", name: "{name}", operation: {group}::{name}::OPERATION, asynchronous: {asynchronous}, parameters: vec![{shapes}] }}')
                emit(f"pub mod {name} {{ use super::*;")
                emit(f'pub const OPERATION: u32 = {sig["operation"]};')
                emit("pub struct Arguments {")
                for key, ty in params.items():
                    emit(f"pub {key}: {self.rust(ty)},")
                emit("}")
                emit("pub fn decode(args: &[seam::HostArg]) -> Result<Arguments, seam::Refusal> {")
                emit(f'if args.len() != {len(params)} {{ return Err(seam::mismatch("{name} arguments")); }}')
                emit("Ok(Arguments {")
                for i, key in enumerate(params):
                    emit(f'{key}: seam::argument(&args[{i}], "{name}.{key}")?,')
                emit("}) }")
                emit(f"pub fn reply(value: {answer}) -> Result<seam::HostValue, seam::Refusal> {{ Ok(seam::HostValue::Plan(value.into_plan()?, <{answer}>::shape())) }}")
                emit("}")
            emit("}")
        emit("pub fn entries() -> Vec<seam::HostBinding> { vec![")
        lines.extend(b + "," for b in bindings)
        emit("] }")
        source = "\n".join(lines)
        return subprocess.run(["rustfmt", "--edition", "2021", "--emit", "stdout"],
                              input=source, capture_output=True, check=True, text=True).stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("schema", type=Path)
    parser.add_argument("--entry", required=True, help="module specifier relative to the declarations")
    parser.add_argument("--rust", required=True, type=Path)
    parser.add_argument("--typescript", required=True, type=Path)
    args = parser.parse_args()
    try:
        contract = Contract(json.loads(args.schema.read_text(), object_pairs_hook=unique))
        rust, ts = contract.rust_source(), contract.typescript(args.entry)
    except (ValueError, KeyError, TypeError, AttributeError, RecursionError) as err:
        parser.error(str(err))
    args.rust.write_text(rust)
    args.typescript.write_text(ts)


if __name__ == "__main__":
    main()
