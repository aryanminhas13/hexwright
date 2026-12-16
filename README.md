# Hexwright

A strong bot for 4-player hex-settlement trading games (the base rules of the
classic board game about settling an island), built to trade with other players
and to reason about the cards opponents are hiding, the way a poker player
reads a range.

> Status: Milestone 1, the rules engine, verified against 23 expert games. The bot, tournament harness, game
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

## Baseline throughput

Random-play games (about 230 turns each, much longer than real games), release
build, 4-core cloud VM:

| Threads | Games/s | Actions/s |
| --- | --- | --- |
| 1 | ~850 | ~1.4M |
| 4 | ~3,400 | ~5.5M |

These are the "before" numbers; profiling and optimisation come later.

## Roadmap

1. Rules engine (this milestone)
2. Tournament harness and baseline bots
3. Determinized Monte Carlo tree search bot
4. Belief tracking over hidden hands, trading and robber policy
5. Head-to-head benchmark against Catanatron's AlphaBeta bot
6. Game service (Axum, WebSockets, Postgres) and practice-mode web UI
7. Learned evaluation (stretch)

## Licence

MIT. This project is not affiliated with or endorsed by the publishers of any
board game; it uses original names and art.
