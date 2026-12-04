// Staged whole-instance reload with static determinism & retroactive replay diff (LLP 1183.009 O6-O10, LLP 1183.015 Rank #1).
import { copyFile, mkdir, rename, rm, stat } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { scanPaths } from '../scripts/determinism.mjs';

/**
 * Builds a candidate artifact into an isolated staged slot, runs optional static
 * determinism checks and retroactive replay verification against a baseline save,
 * and atomically swaps `activePath` only when every gate passes.
 * On any failure, `activePath` remains byte-unchanged and diagnostics are returned.
 */
export async function stageReload({
  activePath,
  stageDir,
  build,
  determinismPaths = [],
  verifyReplay = null,
}) {
  if (determinismPaths.length > 0) {
    const det = await scanPaths(determinismPaths);
    if (!det.ok) {
      return {
        ok: false,
        swapped: false,
        stage: 'determinism',
        message: `refused reload: ${det.violations.length} determinism violation(s) found before build`,
        violations: det.violations,
      };
    }
  }

  await mkdir(stageDir, { recursive: true });
  const token = `${Date.now()}-${Math.random().toString(16).slice(2, 8)}`;
  const stagedPath = join(stageDir, `candidate-${token}.artifact`);
  const backupPath = join(stageDir, `backup-${token}.artifact`);

  try {
    const buildResult = await build(stagedPath);
    if (buildResult && buildResult.ok === false) {
      await rm(stagedPath, { force: true });
      return {
        ok: false,
        swapped: false,
        stage: 'build',
        message: buildResult.message ?? 'candidate build failed; active instance preserved',
      };
    }
    await stat(stagedPath);
  } catch (err) {
    await rm(stagedPath, { force: true });
    return {
      ok: false,
      swapped: false,
      stage: 'build',
      message: err?.message ?? String(err),
    };
  }

  let replay = null;
  if (verifyReplay) {
    replay = await verifyReplay(stagedPath);
    if (!replay || replay.ok === false) {
      await rm(stagedPath, { force: true });
      return {
        ok: false,
        swapped: false,
        stage: 'replay',
        message: replay?.message ?? 'retroactive replay verification failed; active instance preserved',
        replay,
      };
    }
  }

  await mkdir(dirname(activePath), { recursive: true });
  const hadActive = await stat(activePath).then(() => true, () => false);
  if (hadActive) await copyFile(activePath, backupPath);
  try {
    await rename(stagedPath, activePath);
    if (hadActive) await rm(backupPath, { force: true });
  } catch (err) {
    if (hadActive) await rename(backupPath, activePath).catch(() => {});
    await rm(stagedPath, { force: true });
    return { ok: false, swapped: false, stage: 'swap', message: err?.message ?? String(err) };
  }

  return { ok: true, swapped: true, activePath, replay };
}
