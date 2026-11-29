The schedule-7 fixture is written by the VM of fuel schedule 7. Compile
`schedule-7-midrun.js` in module mode, load it into a realm with default limits and session
inputs, and call the export `step` with no arguments and a string result. Encode that
snapshot for `schedule-7-midrun.hex`, as the schedule-5 fixtures are encoded.

The first call answers `8693` at fuel 50,750 and charge 356,141. The program makes each kind
of call fuel schedule 8 changes: method calls of 0, 3 and 8 arguments, calls with fewer and
with more arguments than parameters, an `arguments` object read after its parameter is
reassigned, a rest parameter, recursion 200 frames deep and a throw through `finally`, beside
a getter, a bound function, a native callback and a generator suspended across turns. A
restored image keeps schedule 7, so its three subsequent calls answer and spend as
`schedule-7-midrun.expected` records, and the last call leaves cumulative fuel 161,864,
charge 425,821 bytes and image digest
`843aa21fd372ab0d36eadca0b828becb49a8ff0455ccd1fc98ef1bd8a5f0b7f9`.
