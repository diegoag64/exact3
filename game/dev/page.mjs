// The game's development page follows its serving build's tuning session (LLP 1183.012 V6):
// each part the session answers arrives on `/tune/stream` with its revision, and is installed
// only over an older one, so answers that cross or arrive late change nothing. The stream is
// open only while the page is shown and its game is open, and only for a game that takes look
// parts. The serving build loads this module into the page it serves; nothing of it is in a delivery.

/** The bytes a part's hex text holds. */
export const bytesOf = hex => Uint8Array.from(hex.match(/../g) ?? [], pair => parseInt(pair, 16));

/** Installs, through `install(bytes)`, each part announced to `hear(event)` whose revision is newer
 * than the one installed, one install at a time and in order; `told(message)` hears what failed.
 * `settled()` is the end of the installs begun so far. */
export function follower(install, told = message => console.warn(message)) {
  let installed = -1, queue = Promise.resolve();
  const hear = event => {
    const answer = JSON.parse(event.data);
    if (typeof answer.part !== 'string' || !(answer.revision > installed)) return;
    installed = answer.revision;
    const bytes = bytesOf(answer.part);
    queue = queue.then(() => install(bytes, answer)).catch(error => told(`the look part of revision ${answer.revision} was not installed: ${error.message ?? error}`));
  };
  return { hear, installed: () => installed, settled: () => queue };
}

/** Follows the stream `open()` gives into the looks of the game `win.game` resolves to: opened only
 * when the game takes look parts (V2's seam, `looks(bytes)`), closed on `pagehide` and when the game
 * is closed, opened again on `pageshow`. The page's lifecycle is followed from the call, so a page
 * hidden while its game is still coming opens nothing until it is shown. A page with no `looks`
 * opens nothing and is told so once. */
export async function subscribe(win, open, told = message => console.warn(message), answer = body => fetch('/tune/answer', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })) {
  let source = null, closed = false, hidden = false, start = () => {};
  const end = () => {
    source?.close();
    source = null;
  };
  win.addEventListener('pagehide', () => {
    hidden = true;
    end();
  });
  win.addEventListener('pageshow', () => {
    hidden = false;
    start();
  });
  const game = await Promise.resolve(win.game).catch(() => null);
  if (typeof game?.looks !== 'function' && typeof game?.development !== 'function') return void told('this page takes no look part, so it follows no tuning session; fix: list the game\'s look rows so its page is built with them');
  const f = follower(bytes => game.looks(bytes), told);
  start = () => {
    if (source || closed || hidden) return;
    source = open();
    if (typeof game.looks === 'function') source.addEventListener('message', f.hear);
    source.addEventListener('command', async event => {
      const { id, topic, payload } = JSON.parse(event.data);
      let result;
      try { result = await game.development(topic, bytesOf(payload)); }
      catch (error) { result = { ok: false, message: String(error.message ?? error) }; }
      try { await answer({ id, ...result }); }
      catch (error) { told(`the command answer could not reach the serving build: ${error.message}`); }
    });
    source.addEventListener('watch', async event => {
      const { id, query, entity, component } = JSON.parse(event.data);
      let result;
      try {
        if (typeof game.watch === 'function') result = await game.watch({ query, entity, component });
        else result = { ok: false, message: 'this page exposes no watch hook; add game.watch({ query, entity, component })' };
      } catch (error) { result = { ok: false, message: String(error.message ?? error) }; }
      try { await answer({ id, ...result }); }
      catch (error) { told(`the watch answer could not reach the serving build: ${error.message}`); }
    });
  };
  const close = game.close;
  if (typeof close === 'function') {
    game.close = (...args) => {
      closed = true;
      end();
      return close.apply(game, args);
    };
  }
  start();
  return { ...f, open: () => source !== null };
}

if (typeof window !== 'undefined' && typeof EventSource === 'function' && !window.tuneFollowed) {
  window.tuneFollowed = subscribe(window, () => new EventSource('/tune/stream'));
}
