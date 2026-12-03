export interface Validator<T> {
  readonly kind: string;
  parse(value: unknown): T;
}

export interface PairSchema<A, B> {
  readonly firstKey: string;
  readonly first: Validator<A>;
  readonly secondKey: string;
  readonly second: Validator<B>;
}

export function string(): Validator<string>;
export function number(): Validator<number>;
export function pairSchema<A, B>(
  firstKey: string,
  first: Validator<A>,
  secondKey: string,
  second: Validator<B>,
): PairSchema<A, B>;
export function parsePair<A, B>(
  schema: PairSchema<A, B>,
  input: unknown,
): { first: A; second: B };
export function readBrowserWidth(): number;
