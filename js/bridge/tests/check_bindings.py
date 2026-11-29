"""Regenerate the editor and host bindings and exercise compiler refusals."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def require(command, diagnosis=None):
    result = subprocess.run(command, capture_output=True, text=True)
    output = result.stderr + result.stdout
    if diagnosis is None:
        assert result.returncode == 0, output
    else:
        assert result.returncode and diagnosis in output, output


def check(directory, deps):
    bridge = Path(__file__).resolve().parents[1]
    examples = bridge / "examples"
    schema = examples / "bindings" / "notes.json"
    rust = directory / "notes.rs"
    declarations = directory / "notes.d.ts"
    require([sys.executable, bridge / "generate.py", schema, "--rust", rust,
             "--typescript", declarations, "--entry", "./notes"])
    assert rust.read_bytes() == (examples / "bindings" / "notes.rs").read_bytes()
    assert declarations.read_bytes() == (examples / declarations.name).read_bytes()
    invalid = directory / "invalid.json"
    command = [sys.executable, bridge / "generate.py", invalid, "--rust", rust,
               "--typescript", declarations, "--entry", "./notes"]
    for ty, diagnosis in [("unit?", "optional unit"), ("string??[]", "nested option")]:
        data = json.loads(schema.read_text())
        data["records"]["Note"]["due"] = ty
        invalid.write_text(json.dumps(data))
        require(command, diagnosis)
    data = json.loads(schema.read_text())
    entries = data["hosts"]["store"]["entries"]
    entries["Note"] = entries.pop("save")
    invalid.write_text(json.dumps(data))
    require(command, "Note")
    if deps is None:
        return

    app = directory / "notes.ts"
    source = (examples / app.name).read_text()
    tsc = os.environ.get("EXACT_TSC") or shutil.which("tsc")
    assert tsc, "Put tsc on PATH or set EXACT_TSC to its executable"
    shutil.copyfile(examples / "tsconfig.json", directory / "tsconfig.json")
    typecheck = [tsc, "-p", directory]
    for before, after, error in [
        ("", "", None),
        ("function persist", "function renamed", "Property 'persist' is missing"),
        ("await save(rows)", "await save([{ title: text, due: null }])", "'title'"),
        ("await save(rows)", "await save([{ text }])", "Property 'due' is missing"),
        ("await save(rows)", "await save([{ text: 7, due: null }])", "not assignable to type 'string'"),
    ]:
        app.write_text(source.replace(before, after))
        require(typecheck, error)

    consumer = directory / "consumer.rs"
    consumer.write_text('mod notes; fn main() { let _ = notes::Note { text: String::new(), due: None }; }')
    # A target directory may contain multiple feature sets. Use a library that
    # compiles the positive control, then use that exact artifact for the seed.
    command = [os.environ.get("RUSTC", "rustc"), "--edition=2021", "--emit=metadata",
               "-o", directory / "out.rmeta", "-L", f"dependency={deps}", consumer]
    libraries = sorted(deps.glob("libexact_js_bridge-*.rlib"), key=lambda p: p.stat().st_mtime, reverse=True)
    for lib in libraries:
        compile_with = command + ["--extern", f"exact_js_bridge={lib}"]
        if subprocess.run(compile_with, capture_output=True).returncode == 0:
            break
    else:
        raise AssertionError("positive Rust binding did not compile")
    consumer.write_text(consumer.read_text().replace("text:", "title:"))
    require(compile_with, "has no field named `title`")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--deps", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        check(Path(temp), args.deps)
