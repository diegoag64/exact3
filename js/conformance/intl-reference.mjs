// Record the ECMA-402 reference answers once, from one stated engine, into a checked-in file.
// Usage: TZ=UTC node js/conformance/intl-reference.mjs > js/conformance/tests/intl-reference.json
// Each case is [site, source, answer, mode]. Mode "a" compares the answer; mode "t" compares only
// whether the call throws and with which constructor (the resolved locale or data is outside the
// slice, so the answer itself is another language's or another zone's).
const ENGINE = ["v24.13.1", "78.2", "48.0", "2025c"];
const actual = [process.version, process.versions.icu, process.versions.cldr, process.versions.tz];
if (actual.join() !== ENGINE.join()) {
  console.error(`the reference is recorded from ${ENGINE.join(" ")}, not ${actual.join(" ")}`);
  process.exit(2);
}
if (process.env.TZ !== "UTC") {
  console.error("run with TZ=UTC");
  process.exit(2);
}
const q = JSON.stringify;
const cases = [];
const seen = new Set();
function run(source) {
  try {
    return q(Function(`"use strict"; return (${source});`)()) ?? "undefined";
  } catch (error) {
    return "throw " + error.name;
  }
}
function add(site, source, mode = "a") {
  if (seen.has(source)) return;
  seen.add(source);
  const answer = run(source);
  cases.push([site, source, mode === "t" && !answer.startsWith("throw ") ? "ok" : answer, mode]);
}

// The generated in-slice answers: patterns, transitions, digit options, rounding, plural rules, lists.
for (const tag of ["EN", "en-Latn-US", "iw-il", "sh", "sgn-DE", "sl-rozaj-biske-1994", "en-u-kn-true",
  "de-u-co-phonebk-ca-gregory", "en-t-en-us-h0-hybrid", "en-US-x-use", "en--US", "sr-Latn-RS"]) {
  add("Locale", `Intl.getCanonicalLocales([${q(tag)},${q(tag)}])`);
}
for (const locale of ["en", "en-GB"]) {
  for (const options of [
    {}, { year: "2-digit", month: "2-digit", day: "2-digit" }, { month: "long" },
    { weekday: "long", year: "numeric", month: "long", day: "numeric" },
    { hour: "numeric", minute: "numeric", second: "numeric" },
    { dateStyle: "full", timeStyle: "short" }, { dateStyle: "long" },
    { hour: "numeric", minute: "numeric", hourCycle: "h11" },
    { hour: "2-digit", minute: "numeric", hourCycle: "h24" },
    { fractionalSecondDigits: 3 }, { hour: "numeric", timeZoneName: "shortOffset" },
  ]) {
    const ctor = `new Intl.DateTimeFormat(${q(locale)},${q(options)})`;
    add("DateTimeFormat", `(d=>[d.resolvedOptions(),d.format(0),d.formatToParts(0)])(${ctor})`);
  }
  for (const [zone, times] of [
    ["UTC", [-2208988800001, -1, 0, 1, 1582934520123, 2524607999999]],
    ["America/New_York", [1710053999999, 1710054000000, 1730613599999, 1730613600000, 4102444800000]],
    ["America/Los_Angeles", [1710064799999, 1710064800000, 1730624399999, 1730624400000]],
    ["Europe/London", [1711846799999, 1711846800000, 1729990799999, 1729990800000]],
    ["Australia/Sydney", [1704067200000, 1722470400000, 4102444800000]],
    ["Australia/Lord_Howe", [1704067200000, 1722470400000, 4102444800000]],
    ["Pacific/Apia", [1325239199999, 1325239200000]],
    ["Asia/Tokyo", [0, 1704067200000, 1722470400000, 4102444800000]],
    ["+05:45", [0, 999, -1]],
  ]) {
    const options = { year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric",
      second: "numeric", fractionalSecondDigits: 3, timeZoneName: "longOffset", hourCycle: "h23", timeZone: zone };
    const ctor = `new Intl.DateTimeFormat(${q(locale)},${q(options)})`;
    for (const time of times) {
      add("DateTimeFormat", `(d=>[d.format(${time}),d.formatToParts(${time})])(${ctor})`);
    }
  }
  for (const options of [
    {}, { style: "percent" }, { style: "currency", currency: "USD" },
    { style: "currency", currency: "JPY", currencySign: "accounting" },
    { style: "currency", currency: "CHF", currencyDisplay: "code", roundingIncrement: 5 },
    { style: "currency", currency: "EUR", currencyDisplay: "name" },
    { style: "unit", unit: "meter", unitDisplay: "long" },
    { style: "unit", unit: "kilometer-per-hour" },
    { notation: "compact" }, { notation: "compact", compactDisplay: "long" },
    { notation: "scientific" }, { notation: "engineering" },
    { maximumSignificantDigits: 3 }, { maximumSignificantDigits: 3, roundingPriority: "lessPrecision" },
    { minimumFractionDigits: 3, maximumFractionDigits: 3, trailingZeroDisplay: "stripIfInteger" },
    { useGrouping: "min2", signDisplay: "always" }, { signDisplay: "exceptZero" },
  ]) {
    const ctor = `new Intl.NumberFormat(${q(locale)},${q(options)})`;
    for (const n of ["-0", "0", ".000987654321", "0.615", "1", "1.005", "-1234.5", "999999.999", "1e15", "'3.32101234567890123'"]) {
      add("NumberFormat", `(f=>[f.format(${n}),f.formatToParts(${n})])(${ctor})`);
    }
    add("NumberFormat", `${ctor}.resolvedOptions()`);
  }
  for (const mode of ["ceil", "floor", "expand", "trunc", "halfCeil", "halfFloor", "halfExpand", "halfTrunc", "halfEven"]) {
    const ctor = `new Intl.NumberFormat(${q(locale)},{maximumFractionDigits:1,roundingMode:${q(mode)}})`;
    for (const n of ["'1.35'", "'1.25'", "'-1.35'", "'-1.25'", "'1.251'", "'-0.049'"]) {
      add("NumberFormat", `${ctor}.format(${n})`);
    }
  }
  for (const options of [{}, { type: "ordinal" }, { minimumFractionDigits: 2 }, { maximumFractionDigits: 0, roundingMode: "halfEven" }]) {
    const ctor = `new Intl.PluralRules(${q(locale)},${q(options)})`;
    add("PluralRules", `${ctor}.resolvedOptions()`);
    for (const value of [0, 1, 2, 3, 10, 11, 12, 13, 21, 22, 23, 1.01, -1, -1.5, 1e17]) {
      add("PluralRules", `${ctor}.select(${value})`);
    }
  }
  for (const options of [{}, { sensitivity: "base" }, { sensitivity: "case" }, { sensitivity: "accent" },
    { numeric: true }, { caseFirst: "upper" }, { ignorePunctuation: true }]) {
    const ctor = `new Intl.Collator(${q(locale)},${q(options)})`;
    for (const pair of [["a", "b"], ["a", "A"], ["a", "ä"], ["é", "e\u0301"], ["file2", "file10"],
      ["file01", "file1"], ["résumé", "RESUME"], ["word-word", "wordword"], ["a+b", "ab"]]) {
      add("Collator", `${ctor}.compare(${pair.map(q).join(",")})`);
    }
  }
  for (const type of ["conjunction", "disjunction", "unit"]) for (const style of ["long", "short", "narrow"]) {
    const ctor = `new Intl.ListFormat(${q(locale)},${q({ type, style })})`;
    for (let n = 0; n <= 4; n++) {
      const input = q(["a", "b", "c", "d"].slice(0, n));
      add("ListFormat", `(f=>[f.format(${input}),f.formatToParts(${input})])(${ctor})`);
    }
  }
  for (const style of ["long", "short", "narrow"]) for (const numeric of ["always", "auto"]) {
    const ctor = `new Intl.RelativeTimeFormat(${q(locale)},${q({ style, numeric })})`;
    for (const unit of ["day", "week", "quarter", "years"]) for (const value of ["-2", "-1", "-0", "0", "1", "2", "1234.5"]) {
      add("RelativeTimeFormat", `(f=>[f.format(${value},${q(unit)}),f.formatToParts(${value},${q(unit)})])(${ctor})`);
    }
  }
  for (const text of ["", "a", "ab", "a\u0301b", "x\r\ny", "🚀a", "🇺🇸🇬🇧", "👩🏽‍🚀x", "a\ud800b", "ก้"]) {
    const ctor = `new Intl.Segmenter(${q(locale)})`;
    add("Segmenter", `(s=>[Array.from(s),s.containing(1)])(${ctor}.segment(${q(text)}))`);
  }
}

const latin = (c) => {
  const cp = c.codePointAt(0);
  return cp < 0x250 || cp >= 0x300 && cp < 0x370 || cp >= 0x1E00 && cp < 0x1F00 || cp >= 0x2000 && cp < 0x2070
    || cp >= 0x20A0 && cp < 0x20D0 || cp >= 0xFB00 && cp <= 0xFB06;
};
// The slice: English and British English, Gregorian, Latin digits, root collation.
const IN = ["en", "en-GB"];
const OUT = ["fr", "de-DE", "zh-Hant-TW", "ar-EG", "ja", "th-u-nu-thai", "xx", "und", "en-US", "en-AU"];
const EXT = ["en-u-ca-chinese", "en-u-ca-gregory", "en-u-ca-islamic-civil", "en-u-nu-arab", "en-u-nu-latn",
  "en-u-nu-thai", "en-u-co-phonebk", "en-u-co-emoji", "en-u-hc-h11", "en-u-hc-h23", "en-u-hc-h99", "en-u-kf-upper",
  "en-u-kf-lower", "en-u-kn", "en-u-kn-false", "en-u-kn-maybe", "en-u-fw-mon", "en-GB-u-hc-h12", "en-u-ca-japanese-nu-arab"];
const MALFORMED = ["en--US", "", "i", "123", "en_US", "en-u", "en-x", "en-a-b", "en-US-US-u-kn", "x-private"];
const LISTS = ["[]", "['fr','en-GB']", "['xx','fr']", "['xx','en']", "[5]", "[null]", "[{}]", "new Intl.Locale('en-GB')",
  "[new Intl.Locale('fr'), 'en']", "{length: 1, 0: 'en-GB'}", "5", "null", "true"];

const loc = (l) => (l.startsWith("[") || l.startsWith("{") || l.startsWith("new ") || /^[0-9a-z]+$/.test(l) && !isNaN(l)
  || l === "null" || l === "true" ? l : q(l));

const CTORS = {
  DateTimeFormat: { use: (f) => `[${f}.format(0),${f}.formatToParts(0)]` },
  NumberFormat: { use: (f) => `[${f}.format(-1234.5),${f}.formatToParts(-1234.5)]` },
  PluralRules: { use: (f) => `[${f}.select(1),${f}.select(2),${f}.selectRange(1,2)]` },
  Collator: { use: (f) => `[${f}.compare('a','B'),${f}.compare('a2','a10'),${f}.compare('é','e')]` },
  ListFormat: { use: (f) => `[${f}.format(['a','b','c']),${f}.formatToParts(['a','b','c'])]` },
  RelativeTimeFormat: { use: (f) => `[${f}.format(-1,'day'),${f}.formatToParts(-1,'day')]` },
  Segmenter: { use: (f) => `Array.from(${f}.segment('a\\u0301b'))` },
};
const ro = (f) => `${f}.resolvedOptions()`;
function construct(name, locales, options, mode) {
  const f = `new Intl.${name}(${locales}${options === undefined ? "" : "," + options})`;
  add(`${name} constructor`, `(f=>${CTORS[name].use("f")})(${f})`, mode);
  // resolvedOptions keeps every key the reference keeps; its locale is compared only inside the slice.
  add(`${name} resolvedOptions`, mode === "a" ? ro(f) : `(o=>(delete o.locale, delete o.numberingSystem, delete o.calendar, delete o.collation, delete o.hourCycle, ` +
    `delete o.hour12, Object.keys(o).sort()))(${ro(f)})`, mode);
}

// Locales inside and outside the slice, with and without each Unicode extension key.
for (const name of Object.keys(CTORS)) {
  for (const l of IN) construct(name, q(l), undefined, "a");
  for (const l of OUT) construct(name, q(l), undefined, "t");
  for (const l of EXT) construct(name, q(l), undefined, name === "Collator" && /k[fn]/.test(l) ? "a" : "t");
  for (const l of MALFORMED) construct(name, q(l), undefined, "t");
  for (const l of LISTS) construct(name, l, undefined, "t");
  construct(name, "undefined", undefined, "t");
  construct(name, "'en'", "{localeMatcher:'lookup'}", "a");
  construct(name, "'en'", "{localeMatcher:'best fit'}", "a");
  construct(name, "'en'", "{localeMatcher:'other'}", "t");
  construct(name, "'en'", "null", "t");
  construct(name, "'en'", "'x'", "t");
  add(`${name} supportedLocalesOf`, `Intl.${name}.supportedLocalesOf(['en','en-GB','fr','en-US','xx'])`, "t");
  add(`${name} supportedLocalesOf`, `Intl.${name}.supportedLocalesOf('en--US')`, "t");
  add(`${name} supportedLocalesOf`, `Intl.${name}.supportedLocalesOf('en',{localeMatcher:'x'})`, "t");
}

// Every value each option's specification lists, values outside the list and wrong types.
const BAD = ["'nonsense'", "''", "null", "{}", "Symbol()"];
const OPTIONS = {
  DateTimeFormat: {
    calendar: ["'gregory'", "'chinese'", "'islamic-civil'", "'japanese'", "'iso8601'", "'abc'", "'a'"],
    numberingSystem: ["'latn'", "'arab'", "'thai'", "'xyzzy'", "'a'"],
    hour12: ["true", "false", "0", "'x'"],
    hourCycle: ["'h11'", "'h12'", "'h23'", "'h24'"],
    timeZone: ["'UTC'", "'utc'", "'Etc/UTC'", "'GMT'", "'+01:00'", "'-0530'", "'+05'", "'+25:00'", "'Foo/Bar'",
      "'America/New_York'", "'america/new_york'", "'US/Eastern'", "'Asia/Calcutta'"],
    weekday: ["'narrow'", "'short'", "'long'"], era: ["'narrow'", "'short'", "'long'"],
    year: ["'2-digit'", "'numeric'"], month: ["'2-digit'", "'numeric'", "'narrow'", "'short'", "'long'"],
    day: ["'2-digit'", "'numeric'"], dayPeriod: ["'narrow'", "'short'", "'long'"],
    hour: ["'2-digit'", "'numeric'"], minute: ["'2-digit'", "'numeric'"], second: ["'2-digit'", "'numeric'"],
    fractionalSecondDigits: ["1", "2", "3", "0", "4", "'2'"],
    timeZoneName: ["'short'", "'long'", "'shortOffset'", "'longOffset'", "'shortGeneric'", "'longGeneric'"],
    formatMatcher: ["'basic'", "'best fit'"],
    dateStyle: ["'full'", "'long'", "'medium'", "'short'"], timeStyle: ["'full'", "'long'", "'medium'", "'short'"],
  },
  NumberFormat: {
    numberingSystem: ["'latn'", "'arab'", "'thai'", "'xyzzy'", "'a'"],
    style: ["'decimal'", "'percent'", "'currency'", "'unit'"],
    currency: ["'USD'", "'usd'", "'EUR'", "'JPY'", "'XYZ'", "'US'", "'USDX'"],
    currencyDisplay: ["'code'", "'symbol'", "'narrowSymbol'", "'name'"],
    currencySign: ["'standard'", "'accounting'"],
    unit: ["'meter'", "'kilometer-per-hour'", "'percent'", "'furlong'", "'meter-per-furlong'", "'METER'"],
    unitDisplay: ["'short'", "'narrow'", "'long'"],
    notation: ["'standard'", "'scientific'", "'engineering'", "'compact'"],
    compactDisplay: ["'short'", "'long'"],
    useGrouping: ["true", "false", "'always'", "'auto'", "'min2'", "'true'", "'false'", "0", "''", "null"],
    signDisplay: ["'auto'", "'never'", "'always'", "'exceptZero'", "'negative'"],
    minimumIntegerDigits: ["1", "21", "0", "22", "'3'", "NaN"],
    minimumFractionDigits: ["0", "100", "101", "-1"], maximumFractionDigits: ["0", "100", "101"],
    minimumSignificantDigits: ["1", "21", "0", "22"], maximumSignificantDigits: ["1", "21", "0", "22"],
    roundingIncrement: ["1", "2", "5", "10", "25", "5000", "3", "0", "5001"],
    roundingMode: ["'ceil'", "'floor'", "'expand'", "'trunc'", "'halfCeil'", "'halfFloor'", "'halfExpand'", "'halfTrunc'", "'halfEven'"],
    roundingPriority: ["'auto'", "'morePrecision'", "'lessPrecision'"],
    trailingZeroDisplay: ["'auto'", "'stripIfInteger'"],
  },
  PluralRules: {
    type: ["'cardinal'", "'ordinal'"], minimumIntegerDigits: ["1", "21", "0"],
    minimumFractionDigits: ["0", "2", "101"], maximumSignificantDigits: ["1", "21", "22"],
    roundingMode: ["'halfEven'", "'trunc'"], roundingPriority: ["'morePrecision'", "'lessPrecision'"],
    roundingIncrement: ["1", "5", "3"], trailingZeroDisplay: ["'auto'", "'stripIfInteger'"],
  },
  Collator: {
    usage: ["'sort'", "'search'"], sensitivity: ["'base'", "'accent'", "'case'", "'variant'"],
    ignorePunctuation: ["true", "false"], numeric: ["true", "false"],
    caseFirst: ["'upper'", "'lower'", "'false'"], collation: ["'default'", "'phonebk'", "'emoji'", "'eor'", "'zz'", "'search'", "'standard'"],
  },
  ListFormat: { type: ["'conjunction'", "'disjunction'", "'unit'"], style: ["'long'", "'short'", "'narrow'"] },
  RelativeTimeFormat: {
    numberingSystem: ["'latn'", "'arab'", "'xyzzy'"],
    style: ["'long'", "'short'", "'narrow'"], numeric: ["'always'", "'auto'"],
  },
  Segmenter: { granularity: ["'grapheme'", "'word'", "'sentence'"] },
};
// A value whose answer depends on data outside the slice is compared only for throwing.
const OUTSIDE = /chinese|islamic|japanese|iso8601|arab|thai|phonebk|emoji|eor|'Foo|US\/Eastern|Calcutta|'utc'|'GMT'|Etc\/UTC|'long'.*Generic|Generic|'short'$/;
for (const [name, table] of Object.entries(OPTIONS)) {
  for (const [option, values] of Object.entries(table)) {
    for (const value of [...values, ...BAD]) {
      for (const l of IN) {
        const extra = name === "NumberFormat" && option.startsWith("currency") ? ",currency:'USD',style:'currency'"
          : name === "NumberFormat" && option.startsWith("unit") ? ",unit:'meter',style:'unit'"
            : name === "NumberFormat" && option === "roundingIncrement" ? ",maximumFractionDigits:2,minimumFractionDigits:2" : "";
        const zoneName = name === "DateTimeFormat" && option === "timeZoneName";
        const mode = OUTSIDE.test(value) && !(zoneName && value === "'short'") || BAD.includes(value) ? "t" : "a";
        construct(name, q(l), `{${option}:${value}${extra}}`, mode);
      }
    }
  }
}
// The Locale constructor's options.
for (const [option, values] of Object.entries({
  language: ["'fr'", "'en'", "'e'", "'root'", "'abcdefghi'"], script: ["'Latn'", "'latn'", "'Lat'"],
  region: ["'GB'", "'419'", "'G'"], variants: ["'fonipa'", "'1996-fonipa'", "'fonipa-fonipa'", "'Fonipa'", "'a'"],
  calendar: ["'gregory'", "'chinese'", "'a'"], collation: ["'phonebk'", "'a'"], hourCycle: ["'h23'", "'h25'"],
  caseFirst: ["'upper'", "'up'"], numeric: ["true", "false"], numberingSystem: ["'arab'", "'a'"],
  firstDayOfWeek: ["'mon'", "1", "7", "8", "'a'"],
})) {
  for (const value of [...values, "null", "{}"]) {
    add("Locale constructor", `String(new Intl.Locale('en-US',{${option}:${value}}))`);
  }
}
for (const tag of ["EN", "en-Latn-US", "iw-il", "sh", "sgn-DE", "sl-rozaj-biske-1994", "en-u-kn-true", "hy-SU",
  "ru-SU", "und-SU", "de-u-co-phonebk-ca-gregory", "en-t-en-us-h0-hybrid", "en-US-x-use", "en--US", "sr-Latn-RS",
  "fr", "zh", "zh-TW", "ja-JP", "und", "en-GB", "sv", "und-Latn", "und-419", "cmn-TW", "en-scouse-fonipa",
  "sl-rozaj-solba-1994", "de-1901-1996", "en-US-POSIX", "art-lojban", "ca-ES-valencia", "en-u-ca-islamicc"]) {
  add("Locale getCanonicalLocales", `Intl.getCanonicalLocales([${q(tag)},${q(tag)}])`);
  add("Locale constructor", `String(new Intl.Locale(${q(tag)}))`);
  add("Locale maximize", `String(new Intl.Locale(${q(tag)}).maximize())`, "t");
  add("Locale minimize", `String(new Intl.Locale(${q(tag)}).minimize())`, "t");
}
// Territory aliases with several replacements, in the context of each language.
for (const tag of ["hy-SU", "az-SU", "uk-SU", "ru-SU", "en-SU", "und-SU", "sr-YU", "hr-YU", "sl-YU", "mk-YU", "en-YU",
  "sr-CS", "cs-CS", "nl-AN", "pap-AN", "ar-NT", "uz-SU", "be-SU", "ka-SU", "et-SU", "lv-SU", "lt-SU", "kk-SU",
  "ky-SU", "tg-SU", "tk-SU", "ro-SU", "sk-CS", "de-DD", "en-172", "ru-172", "hy-172", "fr-062", "sq-YU"]) {
  add("Locale aliases", `Intl.getCanonicalLocales(${q(tag)})`);
}
for (const tag of ["en", "en-Latn", "en-US", "en-Latn-US", "en-GB", "en-Latn-GB", "und", "und-US"]) {
  add("Locale maximize", `String(new Intl.Locale(${q(tag)}).maximize())`);
  add("Locale minimize", `String(new Intl.Locale(${q(tag)}).minimize())`);
}
for (const getter of ["baseName", "language", "script", "region", "calendar", "collation", "hourCycle", "caseFirst",
  "numeric", "numberingSystem", "firstDayOfWeek", "variants"]) {
  add("Locale getter", `new Intl.Locale('en-Latn-US-fonipa-u-ca-gregory-co-phonebk-hc-h23-kf-upper-kn-nu-latn-fw-mon').${getter}`);
}
for (const value of ["5", "null", "{}", "Symbol()", "undefined"]) add("Locale constructor", `String(new Intl.Locale(${value}))`);
add("Locale constructor", "Intl.Locale('en')");

// supportedValuesOf: every key, and keys outside the list.
for (const key of ["calendar", "collation", "currency", "numberingSystem", "timeZone", "unit", "nonsense", "", "{}"]) {
  add("supportedValuesOf", `(v=>Array.isArray(v)&&v.every((x,i)=>i==0||v[i-1]<x))(Intl.supportedValuesOf(${q(key)}))`);
  add("supportedValuesOf", `Intl.supportedValuesOf(${q(key)}).includes('UTC')`);
}
add("supportedValuesOf", "Intl.supportedValuesOf('calendar').includes('gregory')");
add("supportedValuesOf", "Intl.supportedValuesOf('numberingSystem').includes('latn')");
add("supportedValuesOf", "Intl.supportedValuesOf('unit').includes('meter')");
add("supportedValuesOf", "Intl.supportedValuesOf('currency').includes('USD')");
add("supportedValuesOf", "Intl.supportedValuesOf()");

// Every IANA zone and link name, offsets and names that are not zones.
const zones = new Set(Intl.supportedValuesOf("timeZone"));
for (const link of ["Asia/Calcutta", "US/Eastern", "US/Pacific", "Europe/Kiev", "Etc/UTC", "Etc/GMT", "GMT", "UTC",
  "Etc/GMT+5", "Etc/GMT-14", "Europe/Copenhagen", "America/Nassau", "Antarctica/Troll", "Asia/Kolkata",
  "Australia/ACT", "Japan", "Zulu", "EST5EDT", "CET", "America/Buenos_Aires"]) zones.add(link);
for (const zone of [...zones].sort()) {
  const options = `{timeZone:${q(zone)},timeZoneName:'longOffset',year:'numeric',month:'numeric',day:'numeric',hour:'numeric',minute:'numeric',hourCycle:'h23'}`;
  add("DateTimeFormat timeZone", `new Intl.DateTimeFormat('en',${options}).format(1700000000000)`, "t");
}

// Numbers as Number, BigInt and decimal strings, from tiny to enormous.
const NUMBERS = ["0", "-0", "1", "-1", "1.5", "0.1", "0.615", "1e21", "1e-7", "5e-324", "1.7976931348623157e308",
  "NaN", "Infinity", "-Infinity", "123456789n", "-5n", "10n**30n", "'1.0'", "'1.00'", "'1e400'", "'-1e-400'", "'0x1F'",
  "'0b101'", "'0o17'", "'  12  '", "'12abc'", "''", "'Infinity'", "'-0'", "'.5'", "'5.'", "'1_000'",
  `'1${"0".repeat(600)}'`, `'0.${"0".repeat(600)}1'`, "'1e+5'", "'1E5'", "true", "null", "undefined", "{}", "[]", "[7]"];
for (const l of IN) {
  for (const options of ["{}", "{maximumFractionDigits:20}", "{notation:'compact'}", "{notation:'scientific'}",
    "{maximumSignificantDigits:2}", "{style:'percent'}"]) {
    for (const n of NUMBERS) {
      add("NumberFormat format", `(f=>[f.format(${n}),f.formatToParts(${n})])(new Intl.NumberFormat(${q(l)},${options}))`);
    }
  }
  for (const n of NUMBERS) {
    add("PluralRules select", `new Intl.PluralRules(${q(l)}).select(${n})`);
    add("PluralRules select", `new Intl.PluralRules(${q(l)},{type:'ordinal'}).select(${n})`);
  }
  for (const [a, b] of [["1", "1"], ["1", "2"], ["0", "1"], ["1", "1.0"], ["2", "1"], ["NaN", "1"], ["1", "undefined"], ["1n", "5"], ["-1", "1"]]) {
    add("PluralRules selectRange", `new Intl.PluralRules(${q(l)}).selectRange(${a},${b})`);
    add("PluralRules selectRange", `new Intl.PluralRules(${q(l)},{type:'ordinal'}).selectRange(${a},${b})`);
  }
  for (const n of ["-0", "0", "-1", "1", "2", "-2", "1.5", "NaN", "Infinity", "'3'", "10n", "1e21"]) {
    for (const numeric of ["always", "auto"]) {
      add("RelativeTimeFormat format", `(f=>[f.format(${n},'day'),f.formatToParts(${n},'day')])(new Intl.RelativeTimeFormat(${q(l)},{numeric:${q(numeric)}}))`);
    }
  }
  for (const unit of ["second", "seconds", "minute", "hour", "day", "week", "month", "quarter", "year", "years", "decade", "Day", "'", "undefined"]) {
    add("RelativeTimeFormat format", `new Intl.RelativeTimeFormat(${q(l)}).format(1,${q(unit)})`);
  }
  // Lists of strings, numbers, lone surrogates and objects.
  for (const list of ["['a']", "[1,2]", "['\\ud800']", "['a','\\udc00b']", "[{}]", "[null]", "['a',undefined]",
    "'ab'", "new Set(['x','y'])", "[]", "undefined", "5", "[Symbol()]", "[1n]"]) {
    add("ListFormat format", `(f=>[f.format(${list}),f.formatToParts(${list})])(new Intl.ListFormat(${q(l)}))`);
  }
  // Collation across and beyond the Latin slice, contractions and implicit weights.
  for (const [a, b] of [["a", "中"], ["中", "文"], ["ŀ", "l·"], ["a", "α"], ["α", "β"], ["a", "\ud800"], ["\udc00", "\ud800"],
    ["😀", "a"], ["ɑ", "a"], ["Æ", "AE"], ["ß", "ss"], ["á̂", "ấ"], ["ǅ", "Dž"], ["ﬁ", "fi"], ["", "̀"],
    ["a", "ア"], ["一", "丁"], ["𠀀", "中"], ["͸", "a"]]) {
    // Outside the Latin slice the order is the collation algorithm's implicit weights, which
    // ECMA-402 leaves to the implementation; only whether the call throws is compared there.
    const mode = [...a + b].every(latin) ? "a" : "t";
    for (const s of ["base", "accent", "variant"]) {
      add("Collator compare", `new Intl.Collator(${q(l)},{sensitivity:${q(s)}}).compare(${q(a)},${q(b)})`, mode);
    }
  }
  for (const [a, b] of [["12", "13"], [1, 2], [null, undefined], [{}, "[object Object]"], ["a", undefined]]) {
    add("Collator compare", `new Intl.Collator(${q(l)}).compare(${q(a) ?? "undefined"},${q(b) ?? "undefined"})`);
  }
  add("Collator compare", `new Intl.Collator(${q(l)},{usage:'search',sensitivity:'base'}).compare('a','A')`);
  // Segmentation of texts the grapheme rules distinguish.
  for (const text of ["्क", "क्ष", "क्‍ष", "a्क", "\ud800", "🏳️‍🌈",
    "각", "\r\n\r", "🇺🇸🇬"]) {
    add("Segmenter segment", `Array.from(new Intl.Segmenter(${q(l)}).segment(${q(text)}),s=>s.segment)`);
  }
}

// Dates: the limits of the time value east and west, and the locale-sensitive prototype methods.
for (const zone of ["UTC", "+01:00", "-01:00", "+14:00", "-12:00", "Asia/Tokyo", "America/Los_Angeles"]) {
  for (const t of ["8.64e15", "-8.64e15", "8.64e15+1", "0", "NaN"]) {
    add("DateTimeFormat limits", `new Intl.DateTimeFormat('en',{timeZone:${q(zone)},year:'numeric',month:'short',day:'numeric',hour:'numeric',minute:'numeric',second:'numeric',fractionalSecondDigits:3,era:'short',timeZoneName:'longOffset'}).format(${t})`,
      /^[+-]|UTC/.test(zone) ? "a" : "t");
  }
}
for (const method of ["toLocaleString", "toLocaleDateString", "toLocaleTimeString"]) {
  for (const args of ["", "'en'", "'fr'", "'en--US'", "'en',{timeZone:'UTC'}", "'en',{dateStyle:'short'}",
    "'en',{timeStyle:'short'}", "'en',{hour:'numeric'}", "'en',{year:'numeric'}", "'en',{calendar:'chinese',timeZone:'UTC'}"]) {
    add(`Date ${method}`, `new Date(0).${method}(${args})`, args.startsWith("'en'") && !args.includes("chinese") && args.includes("UTC") ? "a" : "t");
  }
  add(`Date ${method}`, `new Date(NaN).${method}('en')`);
}
for (const args of ["", "'en'", "'fr'", "'en--US'", "'en',{style:'percent'}", "'en-u-nu-arab'", "'en',{maximumFractionDigits:101}"]) {
  add("Number toLocaleString", `(1234.5).toLocaleString(${args})`, args.startsWith("'en'") && !args.includes("arab") ? "a" : "t");
  add("BigInt toLocaleString", `(12345n).toLocaleString(${args})`, args.startsWith("'en'") && !args.includes("arab") ? "a" : "t");
  add("Array toLocaleString", `[1234.5,new Date(0),null].toLocaleString(${args})`, "t");
}
for (const args of ["'b'", "'b','en'", "'b','fr'", "'b','en--US'", "'B','en',{sensitivity:'base'}", "'中','en'", "'b','en',{usage:'search'}"]) {
  add("String localeCompare", `'a'.localeCompare(${args})`, args.includes("fr") || args.includes("中") ? "t" : "a");
}
for (const method of ["toLocaleLowerCase", "toLocaleUpperCase"]) {
  for (const args of ["", "'en'", "'tr'", "'en--US'", "[]", "['en','tr']", "5", "null"]) {
    add(`String ${method}`, `'Iİiı'.${method}(${args})`, args.includes("tr") ? "t" : "a");
  }
}
// Zone names for named zones: the localized names are outside the slice, so only whether the
// call throws is compared.
for (const zone of ["America/New_York", "Europe/London", "Asia/Kolkata", "+05:30", "UTC"]) {
  for (const name of ["short", "long", "shortOffset", "longOffset", "shortGeneric", "longGeneric"]) {
    add("DateTimeFormat zone names", `new Intl.DateTimeFormat('en',{timeZone:${q(zone)},timeZoneName:${q(name)}}).format(0)`,
      /Offset/.test(name) || zone === "UTC" ? "a" : "t");
  }
}
// A long mantissa with a long negative exponent keeps its exact value.
add("NumberFormat exact strings", "new Intl.NumberFormat('en').format('1'+'0'.repeat(100001)+'e-100001')");
add("NumberFormat exact strings", "new Intl.NumberFormat('en').format('0x'+'f'.repeat(400))");
add("NumberFormat exact strings", "new Intl.NumberFormat('en').format('0x'+'f'.repeat(400)+'g')");
// Controls from the specifications' own rules, past the generated options.
// Rounding at ties in all nine modes, with decimal strings of thousands of digits.
for (const mode of ["ceil", "floor", "expand", "trunc", "halfCeil", "halfFloor", "halfExpand", "halfTrunc", "halfEven"]) {
  for (const n of ["'2.5'", "'-2.5'", "'3.5'", `'2.5${"0".repeat(3000)}'`, `'2.5${"0".repeat(3000)}1'`,
    `'-2.4${"9".repeat(3000)}'`, `'${"9".repeat(2000)}.5'`, "'0.5'", "'-0.5'", "1.5", "2.5", "-2.5", "0.125"]) {
    add("NumberFormat rounding", `new Intl.NumberFormat('en',{maximumFractionDigits:0,roundingMode:${q(mode)},useGrouping:false}).format(${n})`);
  }
}
// Significant and fraction digits under each rounding priority.
for (const priority of ["auto", "morePrecision", "lessPrecision"]) {
  for (const digits of ["minimumSignificantDigits:2,maximumSignificantDigits:3", "maximumFractionDigits:1",
    "maximumSignificantDigits:2,maximumFractionDigits:3", "minimumSignificantDigits:3,minimumFractionDigits:2,maximumFractionDigits:2"]) {
    for (const n of ["1.23456", "123.456", "0.000123456", "98765.4321", "'0.99999'"]) {
      add("NumberFormat digits", `new Intl.NumberFormat('en',{${digits},roundingPriority:${q(priority)}}).format(${n})`);
    }
  }
}
// Compact and scientific notation at every power of ten the data has, and beyond it.
for (let power = -3; power <= 18; power++) {
  for (const notation of ["compact", "scientific", "engineering"]) {
    for (const display of notation === "compact" ? ["short", "long"] : ["short"]) {
      for (const n of [`1e${power}`, `1.5e${power}`, `9.995e${power}`]) {
        add("NumberFormat notation", `new Intl.NumberFormat('en',{notation:${q(notation)},compactDisplay:${q(display)}}).format(${n})`);
      }
    }
  }
}
// Plural operands with visible fraction digits.
for (const options of ["{}", "{minimumFractionDigits:1}", "{maximumFractionDigits:0}", "{minimumSignificantDigits:2}"]) {
  for (const n of ["1", "1.0", "'1.0'", "1.5", "0", "2", "1.04", "1.004"]) {
    add("PluralRules operands", `new Intl.PluralRules('en',${options}).select(${n})`);
    add("PluralRules operands", `new Intl.PluralRules('en',{type:'ordinal',...${options}}).select(${n})`);
  }
}
// Dates at each zone's first and last transition, the repeated and the skipped hour of recent
// years, the rule for later years, and both limits of the time value.
const SLICE_ZONES = ["Africa/Cairo", "Africa/Johannesburg", "America/Anchorage", "America/Argentina/Buenos_Aires",
  "America/Chicago", "America/Denver", "America/Halifax", "America/Havana", "America/Los_Angeles", "America/Mexico_City",
  "America/New_York", "America/Phoenix", "America/Sao_Paulo", "America/St_Johns", "America/Toronto", "America/Vancouver",
  "Asia/Bangkok", "Asia/Dubai", "Asia/Hong_Kong", "Asia/Jerusalem", "Asia/Kathmandu", "Asia/Kolkata", "Asia/Seoul",
  "Asia/Shanghai", "Asia/Singapore", "Asia/Tokyo", "Australia/Adelaide", "Australia/Lord_Howe", "Australia/Perth",
  "Australia/Sydney", "Europe/Amsterdam", "Europe/Berlin", "Europe/Brussels", "Europe/Dublin", "Europe/Kyiv",
  "Europe/London", "Europe/Madrid", "Europe/Moscow", "Europe/Paris", "Europe/Rome", "Europe/Zurich", "Pacific/Apia",
  "Pacific/Auckland", "Pacific/Chatham", "Pacific/Honolulu"];
const offsetOf = (zone) => {
  const f = new Intl.DateTimeFormat("en", { timeZone: zone, timeZoneName: "longOffset" });
  return (t) => f.formatToParts(t).find((p) => p.type === "timeZoneName").value;
};
for (const zone of SLICE_ZONES) {
  const offset = offsetOf(zone);
  const transitions = [];
  const week = 7 * 864e5;
  for (let t = Date.UTC(1970, 0, 1); t < Date.UTC(2040, 0, 1); t += week) {
    if (offset(t) !== offset(t + week)) {
      let [lo, hi] = [t, t + week];
      while (hi - lo > 1000) {
        const mid = lo + Math.floor((hi - lo) / 2000) * 1000;
        if (offset(mid) === offset(lo)) lo = mid; else hi = mid;
      }
      transitions.push(hi);
    }
  }
  const recent = transitions.filter((t) => t >= Date.UTC(2023, 0, 1) && t < Date.UTC(2026, 0, 1));
  const chosen = [...new Set([transitions[0], transitions.at(-1), ...recent].filter((t) => t !== undefined))];
  const ctor = `new Intl.DateTimeFormat('en',{timeZone:${q(zone)},year:'numeric',month:'numeric',day:'numeric',hour:'numeric',minute:'numeric',second:'numeric',hourCycle:'h23',timeZoneName:'longOffset'})`;
  for (const t of [...chosen.flatMap((t) => [t - 1, t, t + 1800000, t + 3600000]), Date.UTC(2100, 0, 15), Date.UTC(2100, 6, 15), 8.64e15, -8.64e15]) {
    add("DateTimeFormat transitions", `${ctor}.format(${t})`);
  }
}
console.log("[\n" + cases.map((c) => q(c)).join(",\n") + "\n]");
