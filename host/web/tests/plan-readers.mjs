import { planRouteTable } from '../serve.mjs';

const [expect, ...names] = process.argv.slice(2);
if (expect !== 'accept' && expect !== 'refuse') throw new Error('expected accept or refuse');
const input = Buffer.from(await Bun.stdin.arrayBuffer());
let at = 0, matched = 0;
for (const name of names) {
  const size = input.readUInt32LE(at);
  at += 4;
  if (at + size > input.length) throw new Error(`${name}: incomplete test input`);
  let refusal;
  try { planRouteTable(input.subarray(at, at + size)); }
  catch (error) { refusal = error.message; }
  at += size;
  if ((refusal === undefined) === (expect === 'accept')) matched++;
  else console.error(`${name}: copied reader: ${refusal ?? 'accepted a noncanonical plan'}`);
}
if (at !== input.length) throw new Error('trailing test input');
console.log(`${matched}/${names.length} copied reader checks matched ${expect}`);
process.exitCode = Number(matched !== names.length);
