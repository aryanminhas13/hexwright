"""Catanatron accumulator: appends one JSON line per finished game.

Use with: catanatron-play --accumulator tools/catanatron_results.py ...
Writes to $HEXWRIGHT_RESULTS (default results.jsonl).
"""
import json
import os

from catanatron.cli.simulation_accumulator import SimulationAccumulator
from catanatron.state_functions import get_actual_victory_points


class ResultsAccumulator(SimulationAccumulator):
    def after(self, game):
        winner = game.winning_color()
        players = [
            {
                "color": p.color.value,
                "bot": type(p).__name__ if not hasattr(p, "COMMAND") else "Hexwright",
                "seat": i,
                "vp": get_actual_victory_points(game.state, p.color),
            }
            for i, p in enumerate(game.state.players)
        ]
        row = {
            "winner": winner.value if winner else None,
            "turns": game.state.num_turns,
            "players": players,
        }
        with open(os.environ.get("HEXWRIGHT_RESULTS", "results.jsonl"), "a") as f:
            f.write(json.dumps(row) + "\n")
