import {check} from './check.mjs';
import {measure} from './measure.mjs';
import {bench} from './bench.mjs';
import {faults} from './faults.mjs';
import {run} from './lean-build.mjs';
console.log('Differential comparison and Lean proofs');await check();
console.log('Source, closure and state tests');console.log(await run(['bun','test','compiler.test.mjs','boundaries.test.mjs']));
console.log('Delivered bytes and build cost');await measure();
console.log('Rust and Bun microbenchmarks');await bench();
console.log('Source transition fault injection');await faults();
for(const cmd of [
 ['cargo','test','--workspace'],
 ['cargo','clippy','--workspace','--all-targets','--','-D','warnings'],
 ['cargo','fmt','--check'],
]) {console.log(cmd.join(' '));console.log(await run(cmd));}
console.log('All available checks passed. Asynchronous resource equivalence remains unqualified.');
