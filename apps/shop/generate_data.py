"""Generate the shop's invented source replies with Python 3."""

import argparse
import json
from pathlib import Path
from random import Random
import sys

ORIGIN = "https://shop.example"
PAGE_SIZE = 24
COLLECTION_COUNT = 84
SEARCH_COUNT = 81
MATERIALS = ("Canvas", "Wool", "Twill", "Flannel", "Denim", "Corduroy")
PLACES = ("Cairn", "Reed", "Dune", "Harbor", "Thicket", "Meadow", "Ridge", "Cove")
COLLECTIONS = (
    "Outer Layers", "Field Gear", "Everyday Carry", "Cold Mornings", "Rainwear",
    "Light Layers", "Workroom", "Weekends", "Trail Goods", "Travel", "Basics", "Workshop",
)


def money(cents):
    return {"amount": f"{cents // 100}.{cents % 100:02}", "currencyCode": "USD"}


def image(key, alt):
    return {"url": f"{ORIGIN}/images/{key}.jpg", "altText": alt}


def handle(title):
    return title.lower().replace(" ", "-")


def card(index, title, cents):
    slug = handle(title)
    return {
        "id": f"product-{index:03}", "handle": slug, "title": title,
        "featuredImage": image(slug, title),
        "priceRange": {"minVariantPrice": money(cents)},
        "compareAtPriceRange": {"minVariantPrice": money(0)},
    }


def collection(index, title):
    slug = handle(title)
    return {
        "id": f"collection-{index:02}", "handle": slug, "title": title,
        "image": image(slug, title),
    }


def pages(cards, name):
    for start in range(0, len(cards), PAGE_SIZE):
        count = min(start + PAGE_SIZE, len(cards))
        yield {
            "nodes": cards[start:count],
            "pageInfo": {"hasNextPage": count < len(cards), "endCursor": f"{name}-{count}"},
        }


def product(item, cents, recommendations):
    slug = item["handle"]
    title = item["title"]
    finishes = ("Fern", "Slate")
    variants = [
        {
            "id": f"variant-{slug}-{finish.lower()}", "title": finish, "availableForSale": True,
            "selectedOptions": [{"name": "Finish", "value": finish}],
            "price": money(cents), "compareAtPrice": None,
        }
        for finish in finishes
    ]
    return {
        "product": {
            "id": item["id"], "handle": slug, "title": title,
            "description": (
                f"The {title} has a soft collar, deep side pockets and a smooth lining. "
                "A sturdy front closure makes it an easy layer for breezy walks."
            ),
            "images": {"nodes": [
                item["featuredImage"], image(f"{slug}-back", f"{title} from the back"),
                image(f"{slug}-detail", f"{title} pocket detail"),
            ]},
            "options": [{"name": "Finish", "optionValues": [{"name": f} for f in finishes]}],
            "variants": {"nodes": variants},
        },
        "productRecommendations": recommendations,
    }


def cart(item, variant, cents, quantity):
    total = money(cents * quantity)
    lines = [{
        "id": "line-outer-01", "quantity": quantity, "cost": {"totalAmount": total},
        "merchandise": {
            "id": variant["id"], "title": variant["title"], "image": item["featuredImage"],
            "product": {key: item[key] for key in ("handle", "title", "featuredImage")},
        },
    }] if quantity else []
    return {
        "cart": {
            "id": "basket-01", "checkoutUrl": f"{ORIGIN}/checkout/basket-01",
            "totalQuantity": quantity, "cost": {"subtotalAmount": total}, "lines": {"nodes": lines},
        },
        "userErrors": [],
    }


def replies():
    files = {}

    def write(name, data):
        files[f"{name}.json"] = (json.dumps({"data": data}, indent=2) + "\n").encode()

    rng = Random(473)
    best = card(1, "Breakwater Jacket", 14237)
    chosen = card(2, "Hearthline Jacket", 12358)
    catalogue = [chosen]
    for i in range(3, COLLECTION_COUNT + 2):
        kind = "Jacket" if i <= SEARCH_COUNT else "Overshirt"
        title = f"{rng.choice(PLACES)} {rng.choice(MATERIALS)} {kind} {i:03}"
        catalogue.append(card(i, title, rng.randrange(5241, 23786)))
    collections = [collection(i, name) for i, name in enumerate(COLLECTIONS, 1)]
    write("home", {"collections": {"nodes": collections}, "products": {"nodes": [best, *catalogue[:9]]}})
    for index, page in enumerate(pages(catalogue, "outer-layers"), 1):
        write(f"collection-{index}", {"collection": {
            "id": collections[0]["id"], "title": collections[0]["title"],
            "description": (
                "Layers for the changing season, with jackets in sturdy weaves and soft finishes. "
                "Find roomy pockets, warm collars and practical cuts."
            ),
            "products": page,
        }})
    matches = [item for item in [*catalogue, best] if "jacket" in item["title"].casefold()]
    for index, page in enumerate(pages(matches, "jacket"), 1):
        write(f"search-{index}", {"search": {"totalCount": len(matches), **page}})

    write("product-breakwater", product(best, 14237, catalogue[:10]))
    detail = product(chosen, 12358, catalogue[1:11])
    write("product-hearthline", detail)
    write("product-missing", {"product": None, "productRecommendations": []})
    variant = detail["product"]["variants"]["nodes"][0]
    for file, operation, quantity in (
        ("cart-create", "cartCreate", 1),
        ("cart-add", "cartLinesAdd", 2),
        ("cart-update-2", "cartLinesUpdate", 2),
        ("cart-update-1", "cartLinesUpdate", 1),
        ("cart-update-0", "cartLinesUpdate", 0),
    ):
        write(file, {operation: cart(chosen, variant, 12358, quantity)})
    return files


def check(destination, expected):
    present = {path.name: path for path in destination.iterdir()} if destination.exists() else {}
    failures = []
    for name in sorted(present.keys() | expected.keys()):
        if name not in expected:
            failures.append(f"{name}: unexpected reply")
        elif name not in present:
            failures.append(f"{name}: missing reply")
        else:
            try:
                if present[name].read_bytes() != expected[name]:
                    failures.append(f"{name}: reply bytes differ")
            except OSError as error:
                failures.append(f"{name}: cannot read reply ({error.strerror})")
    if failures:
        print(*failures, "Run python3 apps/shop/generate_data.py and remove unexpected files.",
              sep="\n", file=sys.stderr)
    return int(bool(failures))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare every reply without writing")
    destination = Path(__file__).with_name("data")
    expected = replies()
    if parser.parse_args().check:
        sys.exit(check(destination, expected))
    destination.mkdir(exist_ok=True)
    for name, body in expected.items():
        (destination / name).write_bytes(body)
