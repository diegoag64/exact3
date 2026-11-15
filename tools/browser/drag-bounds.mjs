export const REACH_MS = 250;

export const DRAG_BOUNDS = { press: 10000, hold: 10000, over: 2000, total: 10000 };

export function reaches(a, [x, y], into) {
  const bottom = into === 'keyboard' ? a.screen?.h - a.screen?.y - a.safeArea?.bottom : a.viewport[1];
  return x >= 0 && x <= a.viewport[0] && y >= 0 && y <= bottom;
}
