"""Extracts player-to-player trades from Colonist replays with their context.

Usage: python3 tools/mlc_trades.py data/replays/*.json > trades.jsonl
One line per offer (118), counter-offer (117) and completed trade (115), with
the turn player, both hands before the event, victory points and turn number.
Colonist resources: 1 lumber, 2 brick, 3 wool, 4 grain, 5 ore.
"""
import json
import sys
from collections import Counter


def merge(a, b):
    if not isinstance(b, dict):
        return b
    if not isinstance(a, dict):
        a = {}
    out = dict(a)
    for k, v in b.items():
        if v is None:
            out.pop(k, None)
        else:
            out[k] = merge(a.get(k), v)
    return out


def hand(state, color):
    cards = (((state.get("playerStates") or {}).get(str(color)) or {}).get("resourceCards") or {}).get("cards") or []
    if isinstance(cards, dict):
        cards = list(cards.values())
    return dict(Counter(c for c in cards if c))


def points(state, color):
    # victoryPointsState keys: 0 settlements, 1 cities, 2 VP cards, 3 largest army, 4 longest road.
    vp = ((state.get("playerStates") or {}).get(str(color)) or {}).get("victoryPointsState") or {}
    weights = {"0": 1, "1": 2, "2": 1, "3": 2, "4": 2}
    return sum(weights.get(k, 1) * (v or 0) for k, v in vp.items())


for path in sys.argv[1:]:
    data = json.load(open(path))["data"]
    order = data["playOrder"]
    state = data["eventHistory"]["initialState"]
    seen_logs = set()
    for ev in data["eventHistory"]["events"]:
        change = ev.get("stateChange") or {}
        logs = (change.get("gameLogState") or {})
        before = state
        state = merge(state, change)
        cur = (state.get("currentState") or {})
        turn_player = (cur.get("currentTurnPlayerColors") or [None])[0]
        for key, entry in logs.items():
            if key in seen_logs or not isinstance(entry, dict):
                continue
            seen_logs.add(key)
            t = (entry.get("text") or {})
            kind = t.get("type")
            if kind not in (115, 117, 118):
                continue
            if kind == 118:
                a, b = t["playerColor"], None
                give, want = t["offeredCardEnums"], t["wantedCardEnums"]
            elif kind == 117:
                a, b = t["playerColorCreator"], t["playerColorOffered"]
                give, want = t["offeredCardEnums"], t["wantedCardEnums"]
            else:
                a, b = t["playerColor"], t["acceptingPlayerColor"]
                give, want = t["givenCardEnums"], t["receivedCardEnums"]
            row = {
                "game": path.split("/")[-1][:8],
                "kind": {115: "trade", 117: "counter", 118: "offer"}[kind],
                "turn": cur.get("completedTurns"),
                "turn_player": turn_player,
                "from": a,
                "to": b,
                "give": give,
                "want": want,
                "hands": {str(c): hand(before, c) for c in order},
                "vp": {str(c): points(before, c) for c in order},
            }
            print(json.dumps(row))
