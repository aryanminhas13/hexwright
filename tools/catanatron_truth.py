"""Catanatron accumulator for checking Hexwright's hand tracker.

Every 15 decisions it writes one JSON line holding each seat's redacted view
(what a bot at that seat is sent) and every seat's true hand. Output goes to
$HEXWRIGHT_TRUTH (default truth.jsonl).
"""
import json
import os

from catanatron.cli.simulation_accumulator import SimulationAccumulator
from catanatron.models.enums import RESOURCES
from catanatron.serialization import client_view, state_to_json
from catanatron.state_functions import player_key


class TruthAccumulator(SimulationAccumulator):
    def before(self, game):
        self.n = 0

    def step(self, game, action):
        self.n += 1
        if self.n % 15:
            return
        doc = state_to_json(game)
        s = game.state
        hands = [
            [s.player_state[f"{player_key(s, c)}_{r}_IN_HAND"] for r in RESOURCES]
            for c in s.colors
        ]
        row = {
            "game": game.id,
            "views": {c.value: client_view(doc, c) for c in s.colors},
            "hands": hands,
        }
        with open(os.environ.get("HEXWRIGHT_TRUTH", "truth.jsonl"), "a") as f:
            f.write(json.dumps(row) + "\n")
