"""Pack the Unicode 18.0.0 properties admitted by ECMA-262."""

import hashlib
import struct
import sys
from collections import defaultdict
from pathlib import Path

ALL = [(0, 0x10FFFF)]
BINARY = """
ASCII
ASCII_Hex_Digit AHex
Alphabetic Alpha
Any
Assigned
Bidi_Control Bidi_C
Bidi_Mirrored Bidi_M
Case_Ignorable CI
Cased
Changes_When_Casefolded CWCF
Changes_When_Casemapped CWCM
Changes_When_Lowercased CWL
Changes_When_NFKC_Casefolded CWKCF
Changes_When_Titlecased CWT
Changes_When_Uppercased CWU
Dash
Default_Ignorable_Code_Point DI
Deprecated Dep
Diacritic Dia
Emoji
Emoji_Component EComp
Emoji_Modifier EMod
Emoji_Modifier_Base EBase
Emoji_Presentation EPres
Extended_Pictographic ExtPict
Extender Ext
Grapheme_Base Gr_Base
Grapheme_Extend Gr_Ext
Hex_Digit Hex
IDS_Binary_Operator IDSB
IDS_Trinary_Operator IDST
ID_Continue IDC
ID_Start IDS
Ideographic Ideo
Join_Control Join_C
Logical_Order_Exception LOE
Lowercase Lower
Math
Noncharacter_Code_Point NChar
Pattern_Syntax Pat_Syn
Pattern_White_Space Pat_WS
Quotation_Mark QMark
Radical
Regional_Indicator RI
Sentence_Terminal STerm
Soft_Dotted SD
Terminal_Punctuation Term
Unified_Ideograph UIdeo
Uppercase Upper
Variation_Selector VS
White_Space space
XID_Continue XIDC
XID_Start XIDS
""".strip().splitlines()


def rows(source, name):
    text = (source / (name + ".txt")).read_text(encoding="utf-8")
    for line in text.splitlines():
        data = line.partition("#")[0].strip()
        if data:
            yield [field.strip() for field in data.split(";")]


def span(text):
    start, _, stop = text.partition("..")
    lo, hi = int(start, 16), int(stop or start, 16)
    assert 0 <= lo <= hi <= ALL[0][1]
    return lo, hi


def packed(values):
    result = []
    for lo, hi in sorted(values):
        if result and lo <= result[-1][1] + 1:
            first, last = result.pop()
            result.append((first, max(last, hi)))
        else:
            result.append((lo, hi))
    return tuple(result)


def subtract(values, excluded):
    i = 0
    for lo, hi in values:
        while i < len(excluded) and excluded[i][1] < lo:
            i += 1
        while i < len(excluded) and excluded[i][0] <= hi:
            first, last = excluded[i]
            if first > lo:
                yield lo, first - 1
            lo = max(lo, last + 1)
            if lo > hi:
                break
            i += 1
        if lo <= hi:
            yield lo, hi


def properties(source):
    tables = {}
    categories = defaultdict(list)
    scripts = defaultdict(list)
    by_script = {}
    for prop, code, name, *aliases in rows(source, "PropertyValueAliases"):
        for alias in [code, name, *aliases]:
            if prop == "gc":
                tables[alias] = tables[f"gc={alias}"] = tables[f"General_Category={alias}"] = ("gc", code)
            elif prop == "sc":
                by_script[alias] = code
                for tag in ["sc", "Script", "scx", "Script_Extensions"]:
                    tables[f"{tag}={alias}"] = (tag[:3] if tag == "scx" else
                                                  "scx" if tag == "Script_Extensions" else "sc", code)

    for bounds, code, *_ in rows(source, "DerivedGeneralCategory"):
        categories[code].append(span(bounds))
    for group in "CLMNPSZ":
        categories[group] = [
            interval for code in list(categories) if len(code) == 2 and code.startswith(group)
            for interval in categories[code]
        ]
    categories["LC"] = [interval for code in ["Lu", "Ll", "Lt"] for interval in categories[code]]

    for bounds, name, *_ in rows(source, "Scripts"):
        scripts[by_script[name]].append(span(bounds))
    scripts["Zzzz"] = list(subtract(ALL, packed(s for values in scripts.values() for s in values)))
    extensions = defaultdict(list)
    removed = []
    for bounds, names, *_ in rows(source, "ScriptExtensions"):
        interval = span(bounds)
        removed.append(interval)
        for name in names.split():
            extensions[by_script[name]].append(interval)
    removed = packed(removed)
    for code, values in scripts.items():
        extensions[code].extend(subtract(packed(values), removed))

    binary = defaultdict(list)
    wanted = {names.split()[0] for names in BINARY}
    for name in ["PropList", "DerivedCoreProperties", "DerivedBinaryProperties",
                 "DerivedNormalizationProps", "emoji-data"]:
        for bounds, prop, *_ in rows(source, name):
            if prop in wanted:
                binary[prop].append(span(bounds))
    binary.update(ASCII=[(0, 127)], Any=ALL,
                  Assigned=list(subtract(ALL, packed(categories["Cn"]))))
    assert wanted == set(binary), wanted - set(binary)
    for names in BINARY:
        name, *aliases = names.split()
        for alias in [name, *aliases]:
            assert alias not in tables
            tables[alias] = ("binary", name)
    sources = {"gc": categories, "sc": scripts, "scx": extensions, "binary": binary}
    sets = {kind: {name: packed(value) for name, value in values.items()} for kind, values in sources.items()}
    return {name: sets[kind].get(key, ()) for name, (kind, key) in tables.items()}


def generate(source, file):
    sums = Path(__file__).with_name("property-inputs.sha256")
    for line in sums.read_text().splitlines():
        wanted, name = line.split()
        actual = hashlib.sha256((source / name).read_bytes()).hexdigest()
        assert actual == wanted, f"{name}: use the pinned Unicode 18.0.0 input"

    aliases, blocks, seen = [], [], {}
    text, ranges = bytearray(), bytearray()
    for name, intervals in sorted(properties(source).items()):
        key = name.encode("ascii")
        if intervals not in seen:
            seen[intervals] = len(blocks)
            blocks.append((len(ranges), len(intervals)))
            for lo, hi in intervals:
                ranges.extend(struct.pack("<II", lo, hi))
        aliases.append((len(text), len(key), seen[intervals]))
        text.extend(key)
    header = struct.pack("<III", len(aliases), len(blocks), len(text))
    index = b"".join(struct.pack("<III", *row) for row in aliases)
    spans = b"".join(struct.pack("<II", *row) for row in blocks)
    table = header + index + spans + text + ranges
    # Hexadecimal text, 64 bytes a line; the build decodes it.
    output = "".join(table[i : i + 64].hex() + "\n" for i in range(0, len(table), 64)).encode()
    file.write_bytes(output)
    # The digest of what was generated; a test refuses a table that differs.
    digest = hashlib.sha256(output).hexdigest()
    file.with_name("properties.sha256").write_text(f"{digest}  {file.name}\n")


if __name__ == "__main__":
    generate(*map(Path, sys.argv[1:]))
