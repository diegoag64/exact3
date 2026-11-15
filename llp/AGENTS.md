# The design record

- Each file is one LLP: `NNNN[.NNN]-slug.type.md`, where the type is `rfc`, `spec`, `research`, `plan`, `principle` or `explainer`. Each keeps the number it was first written under, so a citation in copied code resolves here.
- `0000-exact3.explainer.md` is the map, and every file here has a row in it. Add a row with each new file, and move it to the published table when a full text replaces a stub.
- Every number that code or an LLP cites has a file here, in full or as a stub. A stub has a title, a sentence or two on what the number names, and the status "Stub; public text pending". Cite it by number; do not rely on content it does not have.
- Properties keep their ids (E1, P9, A4, V3) and steps keep their numbers, because code and siblings cite them. Withdraw a property in place; never renumber.
- A design states what holds and why, and the measure that settles it, with a number and its method. It names no people, records no history and no reviews, compares with no other framework and links to nothing private.
- Change an LLP in the same change as the code it governs.
