"""Extract the Intl tables from pinned upstream files in a local directory."""

import hashlib
import io
from pathlib import Path
import struct
import subprocess
import re
import sys
import tarfile
import tempfile
import xml.etree.ElementTree as ET

DATA = Path(__file__).parent / "data"


def digest(blob):
    return hashlib.sha256(blob).hexdigest()


def inputs(directory):
    files = {}
    for line in (DATA / "sources.tsv").read_text().splitlines():
        if not line or line.startswith("#"):
            continue
        name, expected, _ = line.split("\t")
        blob = (directory / name).read_bytes()
        if digest(blob) != expected:
            raise ValueError(f"{name}: upstream digest differs")
        files[name] = blob
    return files


def speakers(blob):
    """Each language's likely territory, from CLDR's territory data: where it is official with the
    most speakers, else where it has the most speakers."""
    best = {}
    for territory in ET.fromstring(blob).findall("./territoryInfo/territory"):
        population = float(territory.attrib["population"])
        for language in territory.findall("./languagePopulation"):
            name = language.attrib["type"].split("_")[0].lower()
            official = "official" in language.get("officialStatus", "")
            rank = (official, population * float(language.attrib["populationPercent"]))
            if rank > best.get(name, ((False, 0), ""))[0]:
                best[name] = (rank, territory.attrib["type"].lower())
    return {name: region for name, (_, region) in best.items()}


def aliases(blob, supplemental):
    root = ET.fromstring(blob)
    likely = speakers(supplemental)
    rows = []
    # A territory alias with several replacements takes the language's likely territory when
    # it is one of them, keyed `territory:<alias>:<language>`; otherwise the first replacement.
    for node in root.findall("./metadata/alias/territoryAlias"):
        before = node.attrib["type"].lower()
        replacements = node.attrib["replacement"].lower().split()
        for language, region in sorted(likely.items()):
            if len(replacements) > 1 and region in replacements[1:]:
                rows.append(f"territory:{before}:{language}\t{region}\n")
    for kind in ["language", "script", "territory", "variant", "subdivision"]:
        for node in root.findall(f"./metadata/alias/{kind}Alias"):
            before = node.attrib["type"].replace("_", "-").lower()
            after = node.attrib["replacement"].replace("_", "-").split()[0].lower()
            rows.append(f"{kind}:{before}\t{after}\n")
    return "".join(sorted(rows)).encode()


def collation(source):
    unicode = {}
    for line in source["UnicodeData.txt"].decode().splitlines():
        code, _, category, klass, _, decomp, *_ = line.split(";")
        unicode[int(code, 16)] = category, int(klass), decomp

    def selected(cp):
        return cp < 0x250 or 0x300 <= cp < 0x370 or 0x1E00 <= cp < 0x1F00 or 0x2000 <= cp < 0x2070 or 0x20A0 <= cp < 0x20D0 or 0xFB00 <= cp <= 0xFB06

    data = {}
    contractions = []
    for line in source["allkeys.txt"].decode().splitlines():
        row = line.split("#", 1)[0].strip()
        if not row or row.startswith("@"):
            continue
        codes, weights = row.split(";")
        cps = tuple(int(cp, 16) for cp in codes.split())
        if len(cps) > 1 and all(selected(cp) for cp in cps):
            found = re.findall(r"\[[*.]([\dA-F]+)\.([\dA-F]+)\.([\dA-F]+)\]", weights)
            contractions.append(struct.pack("<B", len(cps)) + b"".join(struct.pack("<I", cp) for cp in cps)
                                + struct.pack("<B", len(found))
                                + b"".join(struct.pack("<HHH", *(int(p, 16) for p in w)) for w in found))
            continue
        if len(cps) != 1 or not selected(cps[0]):
            continue
        category, klass, decomp = unicode.get(cps[0], ("Cn", 0, ""))
        decomp = tuple(int(cp, 16) for cp in decomp.split()) if decomp and not decomp.startswith("<") else ()
        if not all(selected(cp) for cp in decomp):
            decomp = ()
        weights = re.findall(r"\[[*.]([\dA-F]+)\.([\dA-F]+)\.([\dA-F]+)\]", weights)
        sequence = [tuple(int(part, 16) for part in weight) for weight in weights]
        flags = int(category.startswith(("P", "Z")) or cps[0] in range(9, 14))
        data[cps[0]] = struct.pack("<BBBB", klass, flags, len(decomp), len(sequence)) + bytes().join(
            struct.pack("<I", cp) for cp in decomp
        ) + bytes().join(struct.pack("<HHH", *weight) for weight in sequence)
    # The slice's contractions sit in one row under a key no code point has.
    data[0xFFFFFFFF] = struct.pack("<B", len(contractions)) + b"".join(sorted(contractions))
    header, body = bytearray(struct.pack("<I", len(data))), bytearray()
    for cp, row in sorted(data.items()):
        header.extend(struct.pack("<II", cp, len(body)))
        body.extend(row)
    return bytes(header + body)


def put(rows, key, node):
    if node is not None and node.text and node.text != "↑↑↑" and not node.get("alt"):
        assert all(c not in node.text for c in "\n\t\r"), key
        rows[key] = node.text


def date_formats(rows, root):
    calendar = root.find("./dates/calendars/calendar[@type='gregorian']")
    if calendar is None:
        return
    for section in ["date", "time", "dateTime"]:
        for setting in calendar.findall(f"./{section}Formats/{section}FormatLength"):
            style = setting.attrib["type"]
            path = f"./{section}Format/pattern" if section != "dateTime" else "./dateTimeFormat[@type='atTime']/pattern"
            put(rows, f"date:{section}:{style}", setting.find(path))
    for item in calendar.findall("./dateTimeFormats/availableFormats/dateFormatItem"):
        put(rows, f"date:skeleton:{item.attrib['id']}", item)
    for plural, singular in [("months", "month"), ("days", "day"), ("dayPeriods", "dayPeriod")]:
        for context in calendar.findall(f"./{plural}/{singular}Context"):
            for width in context.findall(f"./{singular}Width"):
                for item in width.findall(f"./{singular}"):
                    put(rows, f"date:{singular}:{context.attrib['type']}:{width.attrib['type']}:{item.attrib['type']}", item)
    for style in ["eraNames", "eraAbbr", "eraNarrow"]:
        for era in calendar.findall(f"./eras/{style}/era"):
            put(rows, f"date:{style}:{era.attrib['type']}", era)
    for key in ["hourFormat", "gmtFormat", "gmtZeroFormat"]:
        put(rows, f"date:zone:{key}", root.find(f"./dates/timeZoneNames/{key}"))
    for zone in root.findall("./dates/timeZoneNames/zone[@type='Etc/UTC']"):
        put(rows, "date:zone:utcLong", zone.find("./long/standard"))


def relative_formats(rows, root):
    units = "second minute hour day week month quarter year".split()
    for field in root.findall("./dates/fields/field"):
        kind = field.attrib["type"]
        if kind.split("-")[0] not in units:
            continue
        for value in field.findall("./relative"):
            put(rows, f"relative:{kind}:{value.attrib['type']}", value)
        for direction in field.findall("./relativeTime"):
            for pattern in direction.findall("./relativeTimePattern"):
                put(rows, f"relative:{kind}:{direction.attrib['type']}:{pattern.attrib['count']}", pattern)


def list_formats(rows, root):
    for setting in root.findall("./listPatterns/listPattern"):
        name = setting.get("type", "standard")
        for part in setting.findall("./listPatternPart"):
            put(rows, f"list:{name}:{part.attrib['type']}", part)


SANCTIONED = set("""
acre bit byte celsius centimeter day degree fahrenheit fluid-ounce foot gallon gigabit
gigabyte gram hectare hour inch kilobit kilobyte kilogram kilometer liter megabit
megabyte meter microsecond mile mile-scandinavian milliliter millimeter millisecond
minute month nanosecond ounce percent petabyte pound second stone terabit terabyte
week yard year
""".split())


def number_formats(rows, root):
    numbers = root.find("./numbers")
    if numbers is None:
        return
    for symbol in numbers.findall("./symbols[@numberSystem='latn']/*"):
        put(rows, f"number:{symbol.tag}", symbol)
    for style in numbers.findall("./decimalFormats[@numberSystem='latn']/decimalFormatLength"):
        name = style.get("type")
        if name is None:
            continue
        for value in style.findall("./decimalFormat/pattern"):
            magnitude = value.get("type")
            if magnitude and len(magnitude) in (4, 7, 10, 13):
                put(rows, f"number:compact:{name}:{len(magnitude) - 1}:{value.get('count')}", value)
    for node in numbers.findall("./currencies/currency"):
        name = node.attrib["type"]
        for value in node.findall("./displayName"):
            if value.get("count"):
                put(rows, f"money:{name}:name:{value.get('count')}", value)
        for value in node.findall("./symbol"):
            style = value.get("alt", "symbol")
            if style in ("symbol", "narrow") and value.text not in (None, "↑↑↑"):
                rows[f"money:{name}:{style}"] = value.text
    for length in root.findall("./units/unitLength"):
        style = length.attrib["type"]
        put(rows, f"unit:{style}:per", length.find("./compoundUnit[@type='per']/compoundUnitPattern"))
        for node in length.findall("./unit"):
            _, name = node.attrib["type"].split("-", 1)
            if name not in SANCTIONED:
                continue
            for value in node.findall("./unitPattern"):
                put(rows, f"unit:{style}:{name}:{value.attrib['count']}", value)
            put(rows, f"unit:{style}:{name}:per", node.find("./perUnitPattern"))
            put(rows, f"unit:{style}:{name}:name", node.find("./displayName"))


def supplemental(source):
    root = ET.fromstring(source["supplementalData.xml"])
    rows = [
        f"digits:{node.attrib['iso4217']}\t{node.attrib['digits']}\n"
        for node in root.findall("./currencyData/fractions/info") if node.attrib["digits"] != "2"
    ]
    for kind, name in [("cardinal", "plurals.xml"), ("ordinal", "ordinals.xml")]:
        root = ET.fromstring(source[name])
        for rules in root.findall("./plurals/pluralRules"):
            if "en" not in rules.attrib["locales"].split():
                continue
            for rule in rules.findall("./pluralRule"):
                expression = rule.text.split("@", 1)[0].strip()
                if expression:
                    rows.append(f"plural:{kind}:{rule.attrib['count']}\t{expression}\n")
    return "".join(sorted(rows)).encode()


def locale_data(source):
    def add(rows, name):
        root = ET.fromstring(source[name + ".xml"])
        date_formats(rows, root)
        relative_formats(rows, root)
        list_formats(rows, root)
        number_formats(rows, root)

    def encode(rows):
        return "".join(f"{key}\t{value}\n" for key, value in sorted(rows.items())).encode()

    en = {}
    add(en, "root")
    add(en, "en")
    gb = dict(en)
    add(gb, "en_001")
    add(gb, "en_GB")
    return {
        "en.tsv": encode(en),
        "en-GB.tsv": encode({key: value for key, value in gb.items() if en.get(key) != value}),
    }


ZONE_NAMES = """
Africa/Cairo Africa/Johannesburg America/Anchorage America/Argentina/Buenos_Aires
America/Chicago America/Denver America/Halifax America/Havana America/Los_Angeles
America/Mexico_City America/New_York America/Phoenix America/Sao_Paulo America/St_Johns
America/Toronto America/Vancouver Asia/Bangkok Asia/Dubai Asia/Hong_Kong Asia/Jerusalem
Asia/Kathmandu Asia/Kolkata Asia/Seoul Asia/Shanghai Asia/Singapore Asia/Tokyo
Australia/Adelaide Australia/Lord_Howe Australia/Perth Australia/Sydney Etc/UTC
Europe/Amsterdam Europe/Berlin Europe/Brussels Europe/Dublin Europe/Kyiv Europe/London
Europe/Madrid Europe/Moscow Europe/Paris Europe/Rome Europe/Zurich Pacific/Apia
Pacific/Auckland Pacific/Chatham Pacific/Honolulu
""".split()


def tzif(blob):
    def header(index):
        assert blob[index:index + 4] == b"TZif"
        return struct.unpack_from(">6I", blob, index + 20)

    gmt, std, leap, times, types, chars = header(0)
    assert blob[4:5] in (b"2", b"3", b"4")
    index = 44 + 5 * times + 6 * types + chars + 8 * leap + std + gmt
    gmt, std, leap, times, types, chars = header(index)
    start = index + 44
    instants = struct.unpack_from(f">{times}q", blob, start)
    indices = blob[start + 8 * times:start + 9 * times]
    type_start = start + 9 * times
    types = [struct.unpack_from(">iBB", blob, type_start + 6 * i) for i in range(types)]
    abbr_start = type_start + 6 * len(types)
    abbreviations = blob[abbr_start:abbr_start + chars]
    footer = blob[abbr_start + chars + 12 * leap + std + gmt:].strip(b"\n")
    # A normalised encoding: the offset in force from each instant where it changes, and the
    # rule for later years. Abbreviations, daylight flags and type numbering are the compiler's
    # choices and the formatter reads none of them, so none is kept.
    rows = [(-2**63, types[0][0])]
    for instant, index in zip(instants, indices):
        if types[index][0] != rows[-1][1]:
            rows.append((instant, types[index][0]))
    # Transitions the rule for later years reproduces are the rule's: dropping them makes the
    # compiler's choice of how many years to write out (`-b slim` or `-b fat`) irrelevant.
    rule = posix_rule(footer.decode()) if footer else None
    while rule and len(rows) > 2 and rows[-1][0] > 0:
        instant, offset = rows[-1]
        if rule(instant) != offset or rule(instant - 1) != rows[-2][1]:
            break
        rows.pop()
    output = struct.pack("<H", len(rows))
    for instant, offset in rows:
        output += struct.pack("<qiBB", instant, offset, 0, 0)
    output += bytes([0]) + footer
    return output


def posix_rule(text):
    """The offset a POSIX TZ string gives at an instant in seconds, as the unit evaluates it."""
    import calendar
    import re as pattern
    token = pattern.match(r"(<[^>]*>|[A-Za-z]{3,})([-+]?[\d:]+)(?:(<[^>]*>|[A-Za-z]{3,})([-+]?[\d:]+)?"
                          r",M(\d+)\.(\d)\.(\d)(?:/([-+]?[\d:]+))?,M(\d+)\.(\d)\.(\d)(?:/([-+]?[\d:]+))?)?$", text)
    if not token:
        raise ValueError(f"rule {text}")

    def seconds(value, default=0):
        if value is None:
            return default
        sign = -1 if value.startswith("-") else 1
        parts = [int(p) for p in value.lstrip("+-").split(":")] + [0, 0]
        return sign * (parts[0] * 3600 + parts[1] * 60 + parts[2])

    standard = -seconds(token.group(2))
    if token.group(3) is None:
        return lambda instant: standard
    daylight = -seconds(token.group(4)) if token.group(4) else standard + 3600

    def change(year, month, week, day, at, previous):
        first = calendar.timegm((year, month, 1, 0, 0, 0))
        first_day = (first // 86400 + 4) % 7
        month_day = 1 + (day - first_day) % 7 + (week - 1) * 7
        days = calendar.monthrange(year, month)[1]
        if month_day > days:
            month_day -= 7
        return calendar.timegm((year, month, month_day, 0, 0, 0)) + seconds(at, 7200) - previous

    def offset(instant):
        import time
        year = time.gmtime(instant).tm_year
        g = token.groups()
        start = change(year, int(g[4]), int(g[5]), int(g[6]), g[7], standard)
        end = change(year, int(g[8]), int(g[9]), int(g[10]), g[11], daylight)
        active = start <= instant < end if start < end else instant >= start or instant < end
        return daylight if active else standard
    return offset


def zones(blob):
    sources = "africa antarctica asia australasia backward europe northamerica southamerica etcetera".split()
    archive = tarfile.open(fileobj=io.BytesIO(blob), mode="r:gz")
    with tempfile.TemporaryDirectory() as temporary:
        directory = Path(temporary)
        for name in sources:
            (directory / name).write_bytes(archive.extractfile(name).read())
        subprocess.run(["zic", "-b", "slim", "-d", "compiled", *sources], cwd=directory, check=True)
        data, rows = bytearray(), {}
        for zone in sorted(ZONE_NAMES):
            name = "UTC" if zone == "Etc/UTC" else zone
            value = tzif((directory / "compiled" / zone).read_bytes())
            rows[zone.lower()] = (name, len(data), len(value))
            data.extend(value)
        # ECMA-402 resolves Etc/UTC, Etc/GMT and GMT to UTC.
        for alias in ["utc", "etc/gmt", "gmt"]:
            rows[alias] = rows["etc/utc"]
        # A Link named in zone.tab is a primary identifier of its own country even where it
        # shares its target's transitions; other Links resolve to their target's name.
        primary = {line.split("\t")[2] for line in archive.extractfile("zone.tab").read().decode().splitlines()
                   if line and not line.startswith("#")}
        links = {}
        for path in sources:
            for line in (directory / path).read_text().splitlines():
                fields = line.split("#", 1)[0].split()
                if fields and fields[0] == "Link":
                    _, target, alias = fields
                    links[alias.lower()] = (target.lower(), alias)
        for alias, (_, spelled) in links.items():
            target = alias
            while target in links and target not in rows:
                target = links[target][0]
            if target in rows and alias not in rows:
                name, start, size = rows[target]
                rows[alias] = (spelled if spelled in primary else name, start, size)
    directory = "".join(f"{key}\t{name}\t{start}\t{size}\n" for key, (name, start, size) in sorted(rows.items()))
    return {"zones.bin": bytes(data), "zones.tsv": directory.encode()}


def main(directory, check=False):
    source = inputs(directory)
    output = {
        "aliases.tsv": aliases(source["supplementalMetadata.xml"], source["supplementalData.xml"]),
        **locale_data(source),
        "supplemental.tsv": supplemental(source),
        **zones(source["tzdata2025c.tar.gz"]),
        "collation.bin": collation(source),
    }
    for name in ["zones.bin", "collation.bin"]:
        blob = output.pop(name)
        output[name + ".hex"] = b"".join(blob[i:i + 64].hex().encode() + b"\n" for i in range(0, len(blob), 64))
    digests = "".join(f"{name}\t{digest(blob)}\n" for name, blob in sorted(output.items()))
    if check:
        # Regeneration on this machine must give the recorded slices byte for byte; the zone
        # encoding keeps none of the compiler's own choices, so another zic gives the same.
        recorded = (DATA / "slices.tsv").read_text()
        if digests != recorded:
            sys.exit("regenerated slices differ from data/slices.tsv:\n" + "".join(
                line for line in digests.splitlines(True) if line not in recorded))
        print("slices match data/slices.tsv")
        return
    for name, blob in output.items():
        (DATA / name).write_bytes(blob)
    (DATA / "slices.tsv").write_text(digests)


if __name__ == "__main__":
    arguments = [a for a in sys.argv[1:] if a != "--check"]
    main(Path(arguments[0]), check="--check" in sys.argv)
