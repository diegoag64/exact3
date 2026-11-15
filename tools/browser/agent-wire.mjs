/** What an op answers while the app is out of the foreground: it is suspended, and answers nothing until it is back. */
export const AWAY = 'the app left the foreground (a share extension or another app took the screen), so it is suspended and every op fails until it is back; `logs` has the host lines up to then';

// Release completed operations' deadlines so a closed driver does not wait for a losing timeout.
export async function waitAtMost(operation, ms, onTimeout) {
  let timer;
  const deadline = new Promise(resolve => { timer = setTimeout(resolve, ms); }).then(onTimeout);
  try { return await Promise.race([operation, deadline]); }
  finally { clearTimeout(timer); }
}
