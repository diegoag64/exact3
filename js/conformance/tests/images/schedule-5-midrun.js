let total = 0;
let cell = 0;
const kept = [];
const bump = () => {
  cell += 1;
  return cell;
};
export function step() {
  const sum = function () {
    let s = 0;
    for (const x of arguments) s += x;
    return s + arguments.length;
  };
  let k = 0;
  const rounds = total === 0 ? 40 : 800;
  for (let i = 0; i < rounds; i++) {
    k += sum(i, 1, 2);
    const it = [i, i + 1].values();
    k += it.next().value + it.next().value;
    k += bump();
    kept.push({ i, s: 'v' + i, a: [i, i] });
    if (kept.length > 50) kept.length = 0;
  }
  total = (total + k) % 1000000007;
  return total + '|' + cell + '|' + kept.length;
}
