# Session replay

Treat poses as private motion data. Record only at the player's request. Use the game's local session wrapper or the pinned host's one-shot debug procedure. Preserve a prior trace before arming another capture. Store raw traces in ignored local output and share a synthetic reproducer with the PR.

Recreate the recording's engine and game revisions, start state, level and seed. Run the game's Windows simulator with --replay FILE --save OUTPUT.png. The first mismatching frame gives a boundary. Run again with --until N at the last good frame, inspect both hands and compare the scene, tick and optional digest. A damaged final record can leave a usable prefix.

Minimize the failing interaction to a pose script or a queued input test. Establish the failure on the original build, then run the same input on the fix. A deliberate behavior change can change a digest. Preserve the old recording and assert the intended result in the new test.
