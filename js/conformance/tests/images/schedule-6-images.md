The schedule-6 fixture is written by the VM of fuel schedule 6. Compile
`schedule-6-midrun.js` in module mode, load it into a realm with default limits and session
inputs, and call the export `step` with no arguments and a string result. Encode that
snapshot for `schedule-6-midrun.hex`, as the schedule-5 fixtures are encoded.

The first call answers `940` at fuel 27,427 and charge 297,108. The program uses each
operation fuel schedule 7 changes: an `arguments` object read after its parameter is
reassigned, a class field, a symbol-keyed write, two reads at one site of a property no
object on the chain has, and `instanceof` against a class. A restored image keeps
schedule 6, so its three subsequent calls answer and spend as
`schedule-6-midrun.expected` records, and the last call leaves cumulative fuel 72,522,
charge 403,860 bytes and image digest
`342958bb6a80ab9a85762de749d4f0d8b3d6dbd6f42dbea91eefc21e4f336dae`.
