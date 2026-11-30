"""Mutate one recorded flight at a time, independently of the solver."""
import struct
import subprocess
from pathlib import Path


def pose(x, y=0):
    return (x, y, 0., 1., 0., 0., 0.)


def root(i, p):
    return "S " + str(i) + " " + " ".join(map(str, p)) + "\nG 0 .1 0 0 0 0 0 1 0 0 0\n"


def flight(tracks, held=()):
    data = bytearray(struct.pack("<IIffI", 1, 1, 0., 1., 256))
    for body, samples in enumerate(tracks):
        data.extend(struct.pack("<II", body in held, len(samples)))
        for k, p in samples:
            data.extend(struct.pack("<I7f", k, *p))
    return data


def publish(poses):
    return struct.pack("<I", 2) + b"".join(struct.pack("<7f", *p) for p in poses)


def check(judge, directory):
    stem = Path(directory) / "control"

    def read(geo, data):
        stem.with_suffix(".geo").write_text(geo)
        stem.with_suffix(".bin").write_bytes(data)
        _, _, excess, _, _, _, holds, _, _ = subprocess.check_output([judge, stem], text=True).split()
        return float(excess), int(holds)

    a, b = pose(-1), pose(0)
    geo = root(0, a) + root(1, b)
    through = flight([[(0, a), (128, b), (256, pose(1))], [(0, b)]])
    assert read(geo, through + publish([pose(1), b]))[0] > .05, "interior flight crossing"
    retry = struct.pack("<I", 3)
    assert read(geo, through + retry + publish([a, b])) == (0, 0), "discarded solve"

    c = pose(.2)
    all_roots = geo + root(2, c)
    still = [[(0, a)], [(0, b)], [(0, c)]]
    assert read(all_roots, flight(still, [0]) + publish([a, b, c])) == (0, 1), "clear held root"
    assert read(all_roots, flight(still, [1]) + publish([a, b, c])) == (0, 0), "held at contact"

    # A projected root may move freely before and after a blocked interval.
    # The pose need not change when the contact releases.
    sampled = bytearray(struct.pack("<IIffI", 4, 1, 0., 1., 256))
    for states in [[(0, 0, a), (127, 1, a), (128, 0, a)], [(0, 0, b)]]:
        sampled.extend(struct.pack("<I", len(states)))
        for k, held, p in states:
            sampled.extend(struct.pack("<II7f", k, held, *p))
    assert read(geo, sampled + publish([a, b])) == (0, 1), "single clear held sample"

    terrain = "T -1 0 -1 -1 0 1 1 0 0\n"
    front, flush, back = pose(0, .11), pose(0, .098), pose(0, -.2)
    geo = root(0, front) + terrain
    entered = flight([[(0, front), (256, flush)]]) + publish([flush])
    assert read(geo, entered + flight([[(0, flush), (256, back)]]) + publish([back]))[0] > .2
    outside = pose(3, .098)
    left = flight([[(0, flush), (256, outside)]]) + publish([outside])
    rear = flight([[(0, outside), (128, pose(3, -.2)), (256, back)]]) + publish([back])
    assert read(geo, entered + left + rear) == (0, 0), "finite footprint released on exit"

    # Each authored solid travels through the same upward cell. A missing
    # cap, cloud face or field must be visible even between clear endpoints.
    import math
    for kind, dimensions in [(0, ".25 0 0"), (3, ".375 .25 .375"), (4, ".375 .25 .375")]:
        above, below = pose(0, .5), pose(0, -.5)
        shape = f"S 0 {' '.join(map(str, above))}\nG {kind} {dimensions} 0 0 0 1 0 0 0\n"
        if kind == 4:
            for i in range(24):
                a = math.tau * i / 24
                shape += f"R {.375 * math.cos(a)} {.375 * math.sin(a)}\n"
        fall = flight([[(0, above), (128, below), (256, above)]]) + publish([above])
        assert read(shape + terrain, fall)[0] > .24, f"missing support for solid {kind}"
