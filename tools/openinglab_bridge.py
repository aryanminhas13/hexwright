"""Bridge from Hexwright to OpeningLab's opening-placement evaluator.

Reads one JSON request per line on stdin and writes one JSON answer per line.
Both projects use the same integer lattice for the board (hex centre at
(2q + r, 3r)), so vertices and edges are matched by coordinates.

Request:
  {"hexes": [{"center": [x, y], "resource": "wood"|..|"desert", "number": n}],
   "ports": [{"vertices": [[x, y], [x, y]], "type": "3:1"|"2:1 wood"|..}],
   "players": 4,
   "placements": [{"player": 0, "vertex": [x, y], "edge": [[x, y], [x, y]]}]}
Answer:
  {"vertex": [x, y], "edge": [[x, y], [x, y]], "score": s, "archetype": "..."}
  or {"error": "..."}

Usage: python3 openinglab_bridge.py /path/to/Catan-Placement-Bot
"""

import json
import sys


def main() -> None:
    sys.path.insert(0, sys.argv[1])
    from catan_engine import OpeningState, PortType, Resource, build_standard_topology
    from catan_engine.board import Port
    from catan_engine.evaluation import rank_placements
    from catan_engine.rules import place_initial_settlement_and_road

    template = build_standard_topology()
    vertex_by_coord = {v.coord: v.id for v in template.vertices.values()}
    edge_by_coords = {
        frozenset(template.vertices[a].coord for a in e.vertex_ids): e.id
        for e in template.edges.values()
    }
    hex_by_center = {(2 * h.axial[0] + h.axial[1], 3 * h.axial[1]): h.id for h in template.hexes.values()}

    def answer(req):
        board = build_standard_topology()
        for h in req["hexes"]:
            hx = board.hexes[hex_by_center[tuple(h["center"])]]
            hx.resource = Resource(h["resource"])
            hx.number = h["number"] or None
        for i, p in enumerate(req["ports"]):
            edge_id = edge_by_coords[frozenset(tuple(c) for c in p["vertices"])]
            edge = board.edges[edge_id]
            port = Port(id="p%02d" % i, type=PortType(p["type"]), edge_id=edge_id, vertex_ids=edge.vertex_ids)
            board.ports[port.id] = port
            edge.port_id = port.id
            for vid in edge.vertex_ids:
                board.vertices[vid].port_id = port.id
        ids = tuple(str(i) for i in range(req["players"]))
        state = OpeningState(board=board, player_ids=ids)
        for pl in req["placements"]:
            if state.current_player_id != str(pl["player"]):
                return {"error": "placement order mismatch"}
            place_initial_settlement_and_road(
                state,
                vertex_by_coord[tuple(pl["vertex"])],
                edge_by_coords[frozenset(tuple(c) for c in pl["edge"])],
            )
        ranked = rank_placements(state)
        if not ranked:
            return {"error": "no placements"}
        best = ranked[0]
        return {
            "vertex": list(board.vertices[best.vertex_id].coord),
            "edge": [list(board.vertices[v].coord) for v in board.edges[best.road_edge_id].vertex_ids],
            "score": best.raw_score,
            "archetype": best.setup_archetype,
        }

    for line in sys.stdin:
        if not line.strip():
            continue
        try:
            out = answer(json.loads(line))
        except Exception as exc:  # report and keep serving
            out = {"error": "%s: %s" % (type(exc).__name__, exc)}
        sys.stdout.write(json.dumps(out) + "\n")
        sys.stdout.flush()


if __name__ == "__main__":
    main()
