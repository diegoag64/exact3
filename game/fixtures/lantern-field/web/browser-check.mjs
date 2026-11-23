/** Drives ten seconds under the held clock and compares the picture with the world. */
export async function driveTenSeconds(game) {
  await game.clock('held');
  const world = await game.advance(600);
  const picture = await game.draw(1);
  if (String(picture.report.tick) !== String(world.tick)) {
    throw Error(`picture tick ${picture.report.tick} differs from world tick ${world.tick}`);
  }
  if (!picture.report.seen?.length) throw Error('picture report contains no drawn records');
  return { tick: world.tick, hash: world.hash, records: picture.report.seen.length };
}
