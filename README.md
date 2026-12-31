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

### Reading hands, trading and openings (Milestone 4)

**Belief tracker.** Every bot keeps a weighted list of possible hands for each
opponent, updated from public events: production, builds, trade offers,
discards, and steals where only the thief and victim see the card. Checked on
the 23 MLC games (replays reveal every hand, so the truth is known):

| Measure (18,912 checks) | Tracker | Naive guess |
| --- | --- | --- |
| Probability on the true hand | 73.1% | - |
| Hand known exactly | 56.0% | - |
| Cards off per hand | 0.54 | 2.56 |

The search bot samples opponents' hands from the tracker instead of dealing
unknown cards uniformly (`mcts-belief`), and can also make and answer 1:1 and
2:1 trade offers (`mcts-trade`).

**OpeningLab openings.** `openinglab+<bot>` lets
[OpeningLab](https://github.com/aryanminhas13/Catan-Placement-Bot), a separate
expert-calibrated opening evaluator, choose the opening settlements and roads,
then hands over to `<bot>`. `tools/openinglab_bridge.py` serves OpeningLab over
stdin/stdout; both projects use the same board lattice, so positions match by
coordinate. Set `OPENINGLAB_PATH` to an OpeningLab checkout.

All on unseen boards 1000-1149, 600 games each (every board, every seat):

| Bot | vs | Win rate | 95% interval | Avg VP |
| --- | --- | --- | --- | --- |
| mcts | 3x heuristic | 30.8% | 27.3% - 34.6% | 7.6 |
| mcts-belief | 3x heuristic | 33.7% | 30.0% - 37.5% | 7.8 |
| mcts-trade | 3x heuristic | 33.5% | 29.8% - 37.4% | 7.9 |
| openinglab+heuristic | 3x heuristic | 22.0% | 18.9% - 25.5% | 7.6 |
| **openinglab+mcts-belief** | 3x heuristic | **38.5%** | 34.7% - 42.5% | 7.9 |

**Expert rules (`mcts-strategy`).** Three rules from a national champion: price
in the expected loss from a 7 when holding more than 7 cards, lean towards a dev
card when over 7, and when one card short of a city or settlement, rob whoever
most likely holds that card (from the belief tracker).

| Bot | vs | Win rate | 95% interval |
| --- | --- | --- | --- |
| mcts-strategy | 3x heuristic | 33.3% | 29.7% - 37.2% |
| openinglab+mcts-strategy | 3x heuristic | 39.2% | 35.3% - 43.1% |
| openinglab+mcts-strategy vs openinglab+mcts-belief, same table | 2x heuristic | 30.0% vs 30.2% | - |

No measurable effect: the search already samples steals from the tracker and
rolls 7s in its playouts, so it finds most of this on its own. The rules stay
as an option for the practice mode, where explaining a move matters as much as
finding it.

What the Milestone 4 numbers say, honestly:

- Belief tracking and OpeningLab openings each point the right way; together the
  bot wins 38.5% against a 25% fair share. Each step is measured on
  the same boards and seats, but neighbouring intervals still overlap, so each needs more
  games before it counts as proven.
- OpeningLab openings do not help the rule-based bot. Its openings plan for
  ports, dev-card lanes and expansion races that the heuristic never carries
  out; the search bot does.
- Trading does not help yet. The offers are narrow (only for a card the bot is
  one short of) and the heuristic opponents accept or refuse by simple rules.

## Benchmark against Catanatron (Milestone 5)

[Catanatron](https://github.com/bcollazo/catanatron) is the best-known
open-source Catan engine; its strongest built-in bot is AlphaBeta (depth 2).
Hexwright plays **inside Catanatron's own engine and rules**, through its stdio
bot protocol, so the result does not depend on Hexwright's rules matching.

- `crates/hexwright-catanatron`: a Catanatron bot that turns each decision into
  a Hexwright view, lets a Hexwright bot choose among Catanatron's legal moves,
  and answers with that move. Catanatron numbers corners and harbour slots the
  same way on every base board, so `layout.json` (made by
  `tools/catanatron_layout.py`) maps them onto Hexwright's lattice once.
- `tools/catanatron_results.py`: an accumulator that logs one line per game.
- Raw results: `benchmarks/catanatron-ab-2v2.jsonl`; summary:
  `python3 tools/catanatron_summary.py`.

**Setup:** 4-player games, 2 Hexwright bots (`openinglab+mcts`) and 2 AlphaBeta
bots at each table, seating shuffled by Catanatron every game, 400 games.

| Side | Games won | Share | 95% interval | Avg VP |
| --- | --- | --- | --- | --- |
| Hexwright (2 seats) | 239 / 400 | **59.8%** | 54.9% - 64.4% | 7.40 |
| AlphaBeta (2 seats) | 161 / 400 | 40.2% | | 6.66 |

Per seat that is 29.9% for each Hexwright bot against 20.1% for each AlphaBeta
bot (fair share 25%). Hexwright wins more from later seats (27% in the first
seat, 32% in the last).

**With hand-reading.** The bridge now rebuilds Hexwright's full public event
log from Catanatron's action history (rolls and the production they cause,
using Catanatron's bank-shortage rule; builds; dev-card buys and plays;
discards; robber moves and steals with the card unknown; bank trades). A
monopoly's take is not in the record, so it is recovered from the bank.
`belief_check` replays logged games against the true hands
(`tools/catanatron_truth.py`): over 26 games, the tracker puts about 62%
probability on the true hand and never rules it out.

| Side (2 seats each, 400 games) | Games won | Share | 95% interval | Avg VP |
| --- | --- | --- | --- | --- |
| Hexwright `openinglab+mcts-belief` | 257 / 400 | **64.2%** | 59.4% - 68.8% | 7.64 |
| AlphaBeta | 143 / 400 | 35.8% | | 6.60 |

That is 32.1% per Hexwright seat against 17.9% per AlphaBeta seat, up from
59.8% without hand-reading. The two runs are separate samples and their
intervals overlap, so the gain points the right way but is not yet proven.

Caveat: no player-to-player trading (Catanatron's bots never trade). Reproduce:

```bash
cargo build --release -p hexwright-catanatron
OPENINGLAB_PATH=/path/to/Catan-Placement-Bot catanatron-play --quiet \
  --accumulator tools/catanatron_results.py \
  --bot "HW=exec:target/release/hexwright-catanatron openinglab+mcts-v2g" \
  --players "AB,AB,HW:timeout_ms=5000,HW:timeout_ms=5000" --num 100
```

## Stronger search (Milestone 6)

Two changes to the search bot, each kept only after beating the previous
version **at the same table** (2 vs 2, every seat rotation):

1. **Richer leaf evaluation** (`eval2.rs`): production weighted by how scarce
   each resource is on the board, the best two settlement spots reachable
   within two roads, harbours that match production, whether the hand can build
   a city, settlement or dev card now, and progress in the longest-road and
   largest-army races. (`mcts-v2`)
2. **Guided look-ahead**: half of the playout moves come from the rule-based
   bot instead of a weighted-random policy, so simulated futures look more like
   real games. (`mcts-v2g`)

| Head-to-head, 2 vs 2 | Boards | Games | New side wins |
| --- | --- | --- | --- |
| mcts-v2 vs mcts-belief | tuning 1-50 | 200 | 55.0% |
| mcts-v2g vs mcts-v2 | tuning 1-50 | 200 | 55.5% |
| **mcts-v2g vs mcts-belief** | **unseen 1000-1099** | **400** | **62.0%** |

Against Catanatron's AlphaBeta (same setup as above, 400 games):

| Hexwright side | Games won | Share | 95% interval |
| --- | --- | --- | --- |
| openinglab+mcts (no hand-reading) | 239 / 400 | 59.8% | 54.9% - 64.4% |
| openinglab+mcts-belief | 257 / 400 | 64.2% | 59.4% - 68.8% |
| **openinglab+mcts-v2g** | **296 / 400** | **74.0%** | **69.5% - 78.1%** |

Per seat that is 37.0% for each Hexwright bot against 13.0% for each AlphaBeta
bot. The interval no longer overlaps the previous version's, so this gain is
real. Raw results: `benchmarks/catanatron-ab-2v2-v2g.jsonl`.

## Trading like Major League Catan players (Milestone 7)

`tools/mlc_trades.py` pulls every player-to-player offer, counter-offer and
completed trade out of the 23 MLC replays, with both hands, points and whose
turn it was; `tools/mlc_trade_stats.py` summarises them.

| Finding (600 completed trades, about 26 a game) | Share |
| --- | --- |
| One card for one card | 45% |
| Player on turn received **more** cards than it gave | 38% |
| ...and in those, the partner held more than 7 cards | 47% (vs 12% in even trades) |
| Player on turn could build something new straight after | 39% |
| Partner was the points leader among the other three | 41% |

So expert partners give two-for-one mostly to shed cards before a 7, and most
trades complete a build. `mlc_offers` turns that into the search's trade
candidates: one-for-one towards a build one or two cards away, asking for two
cards for one when an opponent is over the limit, and paying two for one when
the bot itself is over it. Answers to offers are searched like any move.

| Head-to-head, 2 vs 2 | Boards | Games | New side wins |
| --- | --- | --- | --- |
| mcts-v2g-trade vs mcts-v2g | tuning 1-50 | 200 | 66.0% |
| **mcts-v2g-trade vs mcts-v2g** | **unseen 1000-1099** | **400** | **64.0%** |
| mcts-v2g-seven vs mcts-v2g (7-card cost only, no trading) | tuning 1-50 | 200 | 50.5% |

The last row is the control: the gain comes from trading, not from the cost of
holding over 7 cards.

Two more expert ideas, tested the same way against `mcts-v2g-trade` (tuning
boards, 200 games) and **not kept** because neither won:

| Variant | New side wins |
| --- | --- |
| `mcts-v2g-ally`: no robbing a trade partner for 8 turns, unless they lead by 2+ or are within 2 of winning (in MLC games, partners rob each other 19% of the time vs about 33% by chance) | 46.0% |
| `mcts-v2g-dev`: unplayed dev cards valued by type (monopoly 0.6, knight 0.4, road building 0.3, year of plenty 0.2) instead of 0.3 each | 47.5% |

Partner protection pays off between people who return the favour; these bots
do not, so it only gives up good steals. Per-card values add little because
the search already plays the cards out in its look-ahead.

Advice from strong players' commentary videos, and the value of expansion,
tested the same way (tuning boards, 200 games each, against `mcts-v2g-trade`):

| Variant | New side wins |
| --- | --- |
| `mcts-v2g-exp-hi`: a good spot within two roads worth twice as much | 51.5% |
| `mcts-v2g-exp-lo`: the same spot worth half as much | 52.0% |
| `mcts-v2g-noleader`: no trades with anyone within 2 points of winning | 50.0% |
| `mcts-v2g-holdk`: keep knights unless the robber is on you or the army is in reach | 49.5% |

None is a real change, so none is kept. The search already avoids handing a
near-winner the last card and finds good moments for knights on its own.

## Milestone 9: longer look-ahead

Two ways to think harder, each against `mcts-v2g-trade` (2 vs 2, 200 games):

| Variant | Boards | New side wins |
| --- | --- | --- |
| `mcts-v2g-deep`: playouts run 40 moves instead of 20 | tuning | 45.0% |
| `mcts-v2g-2k`: 2,000 playouts per move instead of 1,000 | tuning | 62.5% |
| `mcts-v2g-2k` | unseen (seeds 1000+) | **61.0%** |

More playouts is the strongest single change since the MLC trading model; it
costs twice the thinking time per move. Longer playouts hurt slightly: the
far end of a random future is mostly noise. `mcts-v2g-2k` is the new best.

Against Catanatron's AlphaBeta (400 games, 2 vs 2, seating shuffled),
`openinglab+mcts-v2g-2k` won **73.8%** of games (36.9% per seat, 95% interval
33.6%-40.3%; AlphaBeta 13.1% per seat), level with `mcts-v2g`'s 74.0%. Its
gains show up against bots that trade; against a bot that never trades, the
extra search changes little. Raw results: `benchmarks/catanatron-ab-2v2-2k.jsonl`. Catanatron's bots never trade, so this milestone cannot
be measured there.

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
4. Belief tracking over hidden hands, trading, robber policy and OpeningLab openings (first version done)
5. Benchmark against Catanatron's AlphaBeta bot (done: 74.0% of 2-vs-2 games)
6. Game service (Axum, WebSockets, Postgres) and practice-mode web UI
7. Learned evaluation (stretch)

## Licence

MIT. This project is not affiliated with or endorsed by the publishers of any
board game; it uses original names and art.
