---
name: exact3-vr
description: Develop, simulate, profile and debug Exact3 OpenXR games on Quest and Windows, including recorded XR input and engine pin changes.
---

# Exact3 VR

Locate the game's build instructions and its pinned engine. Use the game's workspace check when present. For standalone engine work start in game/quest/README.md. Keep poses in metres, +Y up, looking down -Z. Use development builds unless a release was requested.

## Large features

Prove one playable path with placeholder geometry before producing the full asset set. Drive the real input queue through an action and its visible result. Include a cancellation or loss of tracking. Check the player's view and reach before duplicating stations or refining models. Report separately which interactions work, which assets exist and what still needs a person in the headset.

## Pick the check that exercises the change

- Gameplay changes should first run the closest hostless test. Queue head, grip and aim samples with XrInput::queue before advancing the simulation. Exercise down, hold and up edges, then save and restore mid-action where applicable.
- For spatial or visual changes, read the simulator section in the pinned engine's game/quest/README.md. Use the game's simulator entry, run a saved pose script, assert the destination and inspect the PNG. Compare matching views. Label the renderer in the PR. A desktop view cannot certify stereo comfort or controller feel.
- For a reported headset bug, see [Session replay](references/replay.md).
- For rendering, panel, asset or timing changes, see [Performance](references/performance.md).
- For an engine change, keep scenario names, layout, gameplay assertions and asset choices in the game. Prove the shared path with the engine tracking example and a downstream game. Commit and publish the engine revision before updating a shared game pin. Keep comparison worktrees and build outputs separate. Preserve other engine edits.
- For every unattended Quest 3 OpenXR run, follow [Unworn Quest 3 runs](references/performance.md#unworn-quest-3-runs) before launch. Use a separate scripted APK with optional head tracking and run the verified Quest handoff in cleanup. A forced FAR leaves the physical wear sensor disabled. Verify physical wear detection before inviting anyone to put the headset on.
- For deployment, use the game's bounded launcher. Check for an active round before replacing it. Report installation and current stereo submission separately. A boundary prompt or sleeping headset can block the latter.
