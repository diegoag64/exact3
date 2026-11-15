/** The colours that stay one in dark mode (`lower-colour-one-scheme`), past one, as one line: their closing line with
 *  the first three sites' `file:line`, theme tokens included, at the first's place . `contract build --json` lists each, with a token's own repair. contract_lower's
 *  `warning_rank::one_scheme_line` is the same. */
export function oneScheme(warnings) {
  const said = (w) => /warning \[lower-colour-one-scheme\] /.test(w), closing = (w) => /warning \[lower-colour-one-scheme\] these /.test(w);
  const close = warnings.find(closing), sites = warnings.filter((w) => said(w) && !closing(w));
  if (!close || sites.length < 2) return warnings;
  const place = (w) => w.split(' warning [')[0], line = (w) => place(w).replace(/:\d+$/, '');
  const shown = [...sites.slice(0, 3).map(line), ...(sites.length > 3 ? ['…'] : [])].join(', ');
  let message = close.split('] ').slice(1).join('] ').replace(/^(these \d+ (?:\S+ )*?(?:colours|tokens)) /, `$1 (${shown}) `)
    .replace('each line above says how to repair it', '`contract build --json` says how to repair each')
    .replace(" (each token's line says its own repair)", " (`contract build --json` says each token's repair)");
  if (!message.includes('`contract build --json`')) message += ' `contract build --json` names each.';
  const one = `${place(sites[0])} warning [lower-colour-one-scheme] ${message}`;
  return warnings.flatMap((w) => (w === sites[0] ? [one] : w === close || sites.includes(w) ? [] : [w]));
}
