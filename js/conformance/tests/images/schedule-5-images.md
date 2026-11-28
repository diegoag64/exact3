The schedule-5 fixtures use image layout 16. Build revision `8fc81e0fb` and create a realm
with default limits and session inputs. Encode its snapshot before loading a module for
`before-module.hex`. Compile `schedule-5-midrun.js` in module mode, load it, and call the
export `step` with no arguments and a string result. Encode that snapshot for
`schedule-5-midrun.hex`. Each hex file contains the 32 digest bytes followed by the image
bytes, wrapped at 128 hex digits per line.

The empty realm has charge 5 and fuel 0. The first call answers `3440|40|40` at fuel 47,212
and charge 465,304. Loading the bytecode embedded in the second image into the restored empty
realm reaches that same image byte for byte. The three subsequent calls have the answers
and individual fuel debits in `schedule-5-midrun.expected`. Their charges are 2,553,480,
4,215,384 and 7,984,024 bytes. The last call leaves cumulative fuel 1,829,903 and image digest
`6624da954ab3821a9b1f35fb7f4692d83cccca3ecc410dc6ea3b76a9d3e1ab38`.
