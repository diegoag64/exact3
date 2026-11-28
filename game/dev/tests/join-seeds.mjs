/** Each fault must reach its boundary and fail the named picture or control assertion. */
export const seedReasons = {
  'without-present': 'presented lit pixels',
  'hints-dropped': 'labelled sun slider',
  'subscriber-absent': 'subscriber is attached',
  'older-installed': 'older revision cannot replace',
};

export function confirmedSeed(seed, error, applied) {
  return Boolean(applied && seedReasons[seed] && error?.code === 'ERR_ASSERTION'
    && String(error.message).includes(seedReasons[seed]));
}

/** Runs a meeting seed through the same owner as its resource cleanup. */
export async function runSeed(owner, task, seed, applied) {
  return owner.run(async () => {
    try { return await task(); }
    catch (error) {
      if (!confirmedSeed(seed, error, applied())) throw error;
      console.log(JSON.stringify({ seedRefused: seed, assertion: seedReasons[seed] }));
    }
  });
}
