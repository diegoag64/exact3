import { scale } from "./helper";

export function sumScaled(a: number, b: number): number {
  return scale(a, 2) + scale(b, 3);
}

export function hasBrowser(): boolean {
  return typeof window !== "undefined";
}
