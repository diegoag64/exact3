import '../../web/bun-pin.mjs';
// Hourly source mutations cross the same description and command admission paths.
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
async function check(name, library = false) {
  const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', ...(library ? ['--lib'] : ['--test', 'development']), name, '--', '--nocapture'], { stdout: 'pipe', stderr: 'pipe' });
  const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  return { text: out + err, code };
}
for (const library of [false, true]) {
  const good = await check(library ? 'command_defaults' : '', library);
  assert.equal(good.code, 0, good.text);
  if (library) {
    const hex = good.text.match(/^invalid-default-description ([0-9a-f]+)$/m)[1];
    const description = `bytes:${hex}`, input = `describe ${description.length} 0 0\n${description}\n.\n`;
    for (const profile of [[], ['--release']]) {
      const child = Bun.spawn(['cargo', 'run', ...profile, '--quiet', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--bin', 'scene-check', '--', '--resident'], { stdin: new Blob([input]), stdout: 'pipe', stderr: 'pipe', env: { ...process.env, RUSTFLAGS: '', CARGO_ENCODED_RUSTFLAGS: '' } });
      const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
      assert.equal(code, 0, err);
      const answer = JSON.parse(out.trim());
      assert.equal(answer.ok, false);
      assert(answer.message.includes('default') && answer.message.includes('1..=23'), out);
      console.log(`scene checker ${profile.length ? 'release' : 'development'}: invalid development default refused`);
    }
  }
}
for (const [file, from, to, name, library] of [
  ['game/scene-text/src/development.rs', 'command_fields(desc, variant.node)', 'crate::describe::fields(desc, variant.node, None, "", false)', 'declaration_generates_controls'],
  ['game/scene-text/src/development.rs', 'desc\n        .description\n        .check_command_value(variant.node, &checked.bytes)', 'Ok::<(), String>(())', 'a_numeric_wrapper'],
  ['game/core/src/authoring.rs', '    crate::development! { description.check_command_extents()?; }', '', 'an_extent_on_an_incomparable'],
  ['game/core/src/authoring.rs', 'if m.defaulted {', 'if false {', 'a_default_outside', true],
  ['game/scene-text/src/desc.rs', 'description\n            .check_command_extents()\n            .map_err(|e| schema(&e))?;', '', 'a_nested_default', true],
  ['game/scene-text/src/development.rs', 'desc\n        .description\n        .check_command_value(variant.node, &checked.bytes)', 'Ok::<(), String>(())', 'defaulted_command_payload', true],
  ['game/core/src/authoring/command_value.rs', 'is outside extent', 'is outside', 'defaulted_command_payload', true],
]) {
  const source = await readFile(file, 'utf8'), broken = source.replace(from, to);
  assert.notEqual(source, broken);
  try {
    await writeFile(file, broken);
    const failed = await check(name, library);
    assert(failed.code !== 0 && failed.text.includes('... FAILED'), failed.text);
    console.log(`${name}: refused`);
  } finally { await writeFile(file, source); }
}
