export const fixtureDeadlineMs = 20000;

// Observe the fixture's own signal under one host deadline. Navigation may
// destroy an execution context; no promise is held inside a departing page.
export async function fixtureReady(page, fixture, signal) {
  let timer, active = true;
  const waiting = (async () => {
    while (active) {
      try { if (await page.evaluate(signal)) return; }
      catch (error) {
        if (!/Execution context was destroyed|Cannot find context/.test(error.message)) throw error;
      }
      await new Promise(resolve => setTimeout(resolve, 10));
    }
  })();
  try {
    await Promise.race([waiting, new Promise((_, reject) => {
      timer = setTimeout(() => reject(Error(`${fixture} did not become ready within ${fixtureDeadlineMs} ms`)), fixtureDeadlineMs);
    })]);
  } finally { active = false; clearTimeout(timer); }
}
