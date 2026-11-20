export function publicationStyle(element, extra = []) {
  const names = new Set(extra);
  const add = declarations => {
    for (const property of declarations) names.add(property);
  };
  const mediaMatches = media => !media.mediaText || matchMedia(media.mediaText).matches;
  const visit = rules => {
    for (const rule of rules) {
      if (rule instanceof CSSStyleRule) {
        if (element.matches(rule.selectorText)) add(rule.style);
      } else if (rule instanceof CSSImportRule) {
        if (rule.styleSheet && mediaMatches(rule.media) && (!rule.supportsText || CSS.supports(rule.supportsText))) {
          readSheet(rule.styleSheet);
        }
      } else if (rule instanceof CSSLayerBlockRule ||
        rule instanceof CSSMediaRule && mediaMatches(rule.media) ||
        rule instanceof CSSSupportsRule && CSS.supports(rule.conditionText)) {
        visit(rule.cssRules);
      }
    }
  };
  const readSheet = sheet => {
    if (!sheet.disabled && mediaMatches(sheet.media)) visit(sheet.cssRules);
  };
  add(element.style);
  for (const sheet of element.ownerDocument.styleSheets) readSheet(sheet);
  const computed = getComputedStyle(element);
  return Object.fromEntries([...names].sort()
    .map(property => [property, computed.getPropertyValue(property)]));
}

export function styleDifferences(actual, expected) {
  return [...new Set([...Object.keys(actual), ...Object.keys(expected)])].sort()
    .filter(property => actual[property] !== expected[property])
    .map(property => ({ property, expected: expected[property] ?? null, actual: actual[property] ?? null }));
}
