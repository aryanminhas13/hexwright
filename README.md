# Hexwright

A strong bot for 4-player hex-settlement trading games (the base rules of the
classic board game about settling an island), built to trade with other players
and to reason about the cards opponents are hiding, the way a poker player
reads a range.

> Status: Milestone 3. The rules engine matches 23 expert games exactly, the
> tournament harness is in, and the first search bot beats the heuristic
> baseline on unseen boards. Belief tracking and trading are next. The bot, tournament harness, game
> service and practice UI come next. See the roadmap below.

## Why

Most open-source bots for this game never trade with other players, and many
report results from a few dozen games. Hexwright aims to:

- play the full 4-player game, including player-to-player trades;
- track a probability distribution over each opponent's hidden hand;
- prove its strength with a seeded tournament harness and confidence intervals;
- let a person play three strong bots and improve from a post-game review.

## Workspace

| Crate | What it is |
| --- | --- |
| `hexwright-engine` | Deterministic rules engine: board generation, setup, dice, building, robber, development cards, bank and player trades, longest road, largest army, per-player views that hide secrets. No dependencies. |
| `hexwright-sim` | Runs random games in parallel and reports throughput. |
| `hexwright-bots` | Bot interface plus baseline bots: random, weighted random, and a rule-based heuristic bot. |
| `hexwright-arena` | Tournament harness: same seeded boards for every lineup, every bot in every seat, Wilson 95% confidence intervals. |
| `hexwright-replay` | Imports recorded Colonist games and replays them move by move through the engine, checking the state after every turn. |

## Quick start

```sh
cargo test                                   # unit, rule and fuzz tests
cargo run --release -p hexwright-sim 20000   # simulate 20,000 random games
```

```rust
use hexwright_engine::{Config, GameState};

let mut game = GameState::new(Config::default(), 42); // seed -> board and dice
let moves = game.legal_actions();
game.apply(moves[0]).unwrap();
let what_player_1_sees = game.view(1);
```

## Engine design

- **Deterministic.** A game is fully defined by its seed and its action list,
  so any bug reproduces exactly and replays come from the event log.
- **One actor at a time.** `GameState::actor()` says who decides next, which
  covers discards after a 7 and responses to trade offers.
- **Legal moves are checked, not trusted.** `apply` validates every action;
  `legal_actions` is exactly the set that passes `check` (tested).
- **Fair play.** `GameState::view(player)` hides other hands, the deck order
  and other players' development card draws. Bots only get a view.

## Testing

- Rule tests on hand-built positions (distance rule, longest road and road
  cutting, discards, robber, trades, harbours, development card timing, bank
  shortages).
- A fuzzer that plays thousands of random games and checks invariants after
  every action: resource conservation, piece counts, the distance rule,
  victory timing, and award holders.

## Checked against expert games

The strongest test of a rules engine is real games. `hexwright-replay` takes
recorded games from Major League Catan (an invite-only league of top
players, played on Colonist), replays every roll, build, trade, steal and card
through the engine, and after each turn requires the engine's hands, bank,
buildings, roads and robber to match the recording exactly.

| Games | Turns checked | Differences | Winner matches |
| --- | --- | --- | --- |
| 23 | 1,576 | 0 | 23/23 |

```sh
cargo run --release -p hexwright-replay -- data/replays/
```

Raw replays are not committed (they contain player names); put them in
`data/replays/` to run the check locally.

## Tournament harness

```sh
cargo run --release -p hexwright-arena -- --boards 500 heuristic random random random
```

Each board seed is played once per seat rotation, so every bot plays every
seat on every board with the same dice, and luck cancels out across a
lineup (the idea behind duplicate poker and bridge). A deterministic bot
playing three copies of itself scores exactly 25% in every seat, which is a
built-in check that seating is fair.

First leaderboard (500 boards, 2,000 games per bot):

| Bot | vs | Win rate | 95% interval | Avg VP |
| --- | --- | --- | --- | --- |
| heuristic | 3x random | 100.0% | 99.8% - 100% | 10.2 |
| heuristic | 3x weighted random | 100.0% | 99.6% - 100% | 10.1 |
| heuristic | 3x heuristic | 25.0% | 22.4% - 27.8% | 7.6 |

### Search bot (Milestone 3)

`mcts` is information-set Monte Carlo tree search: every simulation deals a
fresh guess at the cards it cannot see, rebuilds a full game from its own
view, and walks one shared tree where each player picks moves by its own
value. Leaves get a 20-move playout and a hand-written evaluation.

Tuning used boards 1-50; the result below is on unseen boards 1000-1149.

| Bot | vs | Games | Win rate | 95% interval | Avg VP |
| --- | --- | --- | --- | --- | --- |
| mcts (1,000 simulations, 20-move playouts) | 3x heuristic | 600 | 30.8% | 27.3% - 34.6% | 7.6 |

| Setting (tuning boards, 200 games each vs 3x heuristic) | Win rate |
| --- | --- |
| 1,000 simulations, no playout | 24.0% |
| 3,000 simulations, no playout | 23.5% |
| 1,000 simulations, 20-move playouts | 38.5% |
| 1,000 simulations, 40-move playouts | 33.5% |
| 2,000 simulations, 20-move playouts | 38.0% |

The gap between tuning boards (38.5%) and fresh boards (30.8%) is why the
headline number is always reported on boards that were not used for tuning.

Beating random bots is only a sanity check. The real bar is the search bot
beating the heuristic, then a head-to-head against Catanatron's AlphaBeta.

## Baseline throughput

Random-play games (about 230 turns each, much longer than real games), release
build, 4-core cloud VM:

| Threads | Games/s | Actions/s |
| --- | --- | --- |
| 1 | ~850 | ~1.4M |
| 4 | ~3,400 | ~5.5M |

These are the "before" numbers; profiling and optimisation come later.

## Roadmap

1. Rules engine (done, verified against 23 MLC games)
2. Tournament harness and baseline bots (done)
3. Determinized Monte Carlo tree search bot (first version done)
4. Belief tracking over hidden hands, trading and robber policy
5. Head-to-head benchmark against Catanatron's AlphaBeta bot
6. Game service (Axum, WebSockets, Postgres) and practice-mode web UI
7. Learned evaluation (stretch)

## Licence

MIT. This project is not affiliated with or endorsed by the publishers of any
board game; it uses original names and art.
