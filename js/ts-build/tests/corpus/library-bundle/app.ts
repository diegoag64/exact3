import { number, pairSchema, string, parsePair } from "tiny-schema";

const ItemSchema = pairSchema("id", string(), "count", number());

export function parseItem(raw: string): { id: string; count: number } {
  const parsed = parsePair(ItemSchema, JSON.parse(raw));
  return { id: parsed.first, count: parsed.second };
}
