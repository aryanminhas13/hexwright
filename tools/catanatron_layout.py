"""Writes Catanatron's fixed BASE-map layout in Hexwright lattice coordinates.

Catanatron numbers nodes and places harbour slots the same way on every BASE
board (only resources, numbers and harbour kinds are shuffled), so the mapping
is computed once and checked in as crates/hexwright-catanatron/layout.json.
Run with the Python that has catanatron installed.
"""
import itertools
import json
import sys

from catanatron.models.map import BASE_MAP_TEMPLATE, CatanMap, Port
from catanatron.models.enums import EdgeRef, NodeRef

ORDER = [NodeRef.NORTH, NodeRef.NORTHEAST, NodeRef.SOUTHEAST, NodeRef.SOUTH, NodeRef.SOUTHWEST, NodeRef.NORTHWEST]
OFFSETS = [(0, -2), (1, -1), (1, 1), (0, 2), (-1, 1), (-1, -1)]

m = CatanMap.from_template(BASE_MAP_TEMPLATE)


def attempt(flip):
    pos = {}
    centers = {}
    for (x, y, z), t in m.land_tiles.items():
        q, r = x, (-z if flip else z)
        cx, cy = 2 * q + r, 3 * r
        centers[(x, y, z)] = (cx, cy)
        for ref, (dx, dy) in zip(ORDER, OFFSETS):
            p = (cx + dx, cy + dy)
            if pos.setdefault(t.nodes[ref], p) != p:
                return None
    return pos, centers


for flip in (False, True):
    got = attempt(flip)
    if got:
        break
else:
    sys.exit("no consistent mapping")
pos, centers = got
assert len(pos) == 54 and len(set(pos.values())) == 54
ports = []
for coord, t in m.tiles.items():
    if isinstance(t, Port):
        land = sorted(t.edges[EdgeRef[t.direction.name]])
        assert all(n in pos for n in land), (coord, land)
        ports.append({"coordinate": list(coord), "nodes": land})
out = {
    "nodes": [list(pos[i]) for i in range(54)],
    "tiles": [{"coordinate": list(c), "center": list(v)} for c, v in centers.items()],
    "ports": ports,
}
json.dump(out, open(sys.argv[1], "w"), indent=1)
print("flip", flip, "ok")
