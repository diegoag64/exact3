/** Each fault must reach its boundary and fail the named picture or control assertion. */
export const seedReasons = {
  'delivery-not-restored': 'delivery samples preserve the serving look text',
  'command-extent-ignored': 'command SetHour:',
  'command-not-queued': 'the counted command fills four actual garden cells',
  'command-count-dropped': 'the positional command generates a count control',
  'command-hints-dropped': 'the declared hour generates a hinted field',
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
