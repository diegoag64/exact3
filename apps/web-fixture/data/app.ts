export function countLetters(text: string): number {
  let total = 0;
  for (let index = 0; index < text.length; index++) {
    if (text.charCodeAt(index) === 97) total++;
  }
  return total;
}
