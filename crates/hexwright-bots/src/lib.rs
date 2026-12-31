//! Baseline bots. Every bot sees only its own `PlayerView` plus the list of
//! legal actions, never the full game state.

pub mod belief;
pub mod eval2;
mod heuristic;
pub mod mcts;
pub mod openinglab;
pub mod sample;

pub use heuristic::HeuristicBot;
pub use mcts::{MctsBot, MctsConfig};

use hexwright_engine::{Action, PlayerView, Rng};

pub trait Bot: Send {
    fn name(&self) -> String;
    /// Picks one of `legal` (never empty).
    fn act(&mut self, view: &PlayerView, legal: &[Action]) -> Action;
}

/// Picks uniformly among legal actions.
pub struct RandomBot {
    rng: Rng,
}

impl RandomBot {
    pub fn new(seed: u64) -> Self {
        RandomBot {
            rng: Rng::new(seed),
        }
    }
}

impl Bot for RandomBot {
    fn name(&self) -> String {
        "random".into()
    }

    fn act(&mut self, _view: &PlayerView, legal: &[Action]) -> Action {
        legal[self.rng.below(legal.len() as u32) as usize]
    }
}

/// Random, but strongly prefers building to ending the turn.
pub struct WeightedRandomBot {
    rng: Rng,
}

impl WeightedRandomBot {
    pub fn new(seed: u64) -> Self {
        WeightedRandomBot {
            rng: Rng::new(seed),
        }
    }
}

impl Bot for WeightedRandomBot {
    fn name(&self) -> String {
        "weighted-random".into()
    }

    fn act(&mut self, _view: &PlayerView, legal: &[Action]) -> Action {
        let weight = |a: &Action| -> u32 {
            match a {
                Action::BuildCity(_) => 60,
                Action::BuildSettlement(_) => 40,
                Action::BuildRoad(_) => 6,
                Action::BuyDevCard => 15,
                Action::OfferTrade { .. } => 1,
                Action::BankTrade { .. } => 2,
                _ => 10,
            }
        };
        let total: u32 = legal.iter().map(weight).sum();
        let mut x = self.rng.below(total);
        for a in legal {
            if x < weight(a) {
                return *a;
            }
            x -= weight(a);
        }
        legal[0]
    }
}

/// Builds a bot from its name, for command lines and configs.
pub fn by_name(name: &str, seed: u64) -> Option<Box<dyn Bot>> {
    Some(match name {
        "random" => Box::new(RandomBot::new(seed)),
        "weighted-random" | "weighted" => Box::new(WeightedRandomBot::new(seed)),
        "heuristic" => Box::new(HeuristicBot::new()),
        "mcts" => Box::new(MctsBot::new(MctsConfig::default(), seed)),
        "mcts-belief" => Box::new(MctsBot::new(
            MctsConfig {
                use_belief: true,
                ..MctsConfig::default()
            },
            seed,
        )),
        "mcts-v2" => Box::new(MctsBot::new(
            MctsConfig {
                use_belief: true,
                eval2: true,
                ..MctsConfig::default()
            },
            seed,
        )),
        "mcts-v2g" => Box::new(MctsBot::new(
            MctsConfig {
                use_belief: true,
                eval2: true,
                guided: 50,
                ..MctsConfig::default()
            },
            seed,
        )),
        "mcts-v2g-seven" => {
            // Ablation: the 7-card cost without trading.
            let mut b = MctsBot::new(
                MctsConfig {
                    use_belief: true,
                    eval2: true,
                    guided: 50,
                    ..MctsConfig::default()
                },
                seed,
            );
            b.weights.seven = 0.2;
            Box::new(b)
        }
        "mcts-v2g-trade" | "mcts-v2g-ally" | "mcts-v2g-dev" | "mcts-v2g-exp-hi"
        | "mcts-v2g-exp-lo" | "mcts-v2g-noleader" | "mcts-v2g-holdk" | "mcts-v2g-deep"
        | "mcts-v2g-2k" => {
            let mut b = MctsBot::new(
                MctsConfig {
                    use_belief: true,
                    eval2: true,
                    guided: 50,
                    trades: true,
                    mlc_trades: true,
                    protect_partners: name == "mcts-v2g-ally",
                    no_feed_leader: name == "mcts-v2g-noleader",
                    hold_knights: name == "mcts-v2g-holdk",
                    // Longer look-ahead: each playout runs twice as many moves,
                    // or the search runs twice as many playouts.
                    playout_actions: if name == "mcts-v2g-deep" { 40 } else { 20 },
                    iterations: if name == "mcts-v2g-2k" { 2000 } else { 1000 },
                    ..MctsConfig::default()
                },
                seed,
            );
            // MLC partners shed cards over the limit: price in the 7.
            b.weights.seven = 0.2;
            // How much a good spot two roads away is worth, vs building now.
            if name == "mcts-v2g-exp-hi" {
                b.weights.expansion *= 2.0;
            }
            if name == "mcts-v2g-exp-lo" {
                b.weights.expansion *= 0.5;
            }
            if name == "mcts-v2g-dev" {
                // Aryan's ranking: monopoly strongest, year of plenty weakest,
                // knights both defend and scale. VP cards already count as points.
                b.weights.dev_values = Some([0.4, 0.3, 0.2, 0.6, 0.0]);
            }
            Box::new(b)
        }
        "mcts-strategy" => Box::new(MctsBot::new(
            MctsConfig {
                use_belief: true,
                strategy: true,
                ..MctsConfig::default()
            },
            seed,
        )),
        "mcts-trade" => Box::new(MctsBot::new(
            MctsConfig {
                use_belief: true,
                trades: true,
                ..MctsConfig::default()
            },
            seed,
        )),
        other if other.starts_with("openinglab+") => {
            let inner = by_name(&other["openinglab+".len()..], seed)?;
            Box::new(openinglab::OpeningLabBot::new(inner))
        }
        other => {
            // mcts-N[-pM]: N simulations per decision, M playout actions.
            let rest = other.strip_prefix("mcts-")?;
            let mut parts = rest.split("-p");
            let iterations = parts.next()?.parse().ok()?;
            let playout_actions = parts.next().map(|x| x.parse().ok()).unwrap_or(Some(0))?;
            let cfg = MctsConfig {
                iterations,
                playout_actions,
                ..MctsConfig::default()
            };
            Box::new(MctsBot::new(cfg, seed))
        }
    })
}
