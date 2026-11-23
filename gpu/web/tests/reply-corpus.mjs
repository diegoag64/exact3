/** Loads the generated reply examples without keeping binary fixtures in the tree. */
export async function loadReplyCorpus(fetcher = fetch) {
  const response = await fetcher('./reply-cases.hex.txt');
  if (!response.ok) throw Error('reply corpus missing; fix: generate and serve reply-cases.hex.txt');
  const hex = (await response.text()).replace(/\s/g, '');
  if (!hex.length || hex.length % 2 || /[^0-9a-f]/i.test(hex))
    throw Error('reply corpus malformed; fix: serve complete hexadecimal bytes');
  return Uint8Array.from(hex.match(/../g), pair => Number.parseInt(pair, 16));
}
