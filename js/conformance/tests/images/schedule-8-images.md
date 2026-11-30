The schedule-8 fixture is written by the VM and compiler of fuel schedule 8. Compile
`schedule-8-midrun.js` in module mode, load it into a realm with default limits and session
inputs, and call the export `step` with no arguments and a string result. Encode that
snapshot for `schedule-8-midrun.hex`, as the schedule-5 fixtures are encoded.

The first call answers `4249` at fuel 86,638 and charge 493,115. The program uses each form
the compiler of fuel schedule 10 emits otherwise: closures over bindings nothing reassigns
(a `const`, a parameter, a loop's binding, `this` in an arrow) and over one that is
reassigned, `for`-`of` over an array with a hole, a `Map`, its key iterator left by `break`,
a `Set`, a string, a generator and a hand-written iterator with `return`, class fields with
constant, computed and private names in a base and a derived class, functions made in a
loop, and object spread of a getter, a symbol key, an instance, an array, `null` and a
string, beside a generator suspended across turns. A restored image keeps schedule 8 and
the instructions its compiler emitted, so its three subsequent calls answer and spend as
`schedule-8-midrun.expected` records, and the last call leaves cumulative fuel 293,786,
charge 775,315 bytes and image digest
`9480ab299c35a55991d824baeff326b1dc4f348a0a523b0abfcc273f2d30e308`.
