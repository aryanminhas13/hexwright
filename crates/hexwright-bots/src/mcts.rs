//! Information-set Monte Carlo tree search.
//!
//! Each simulation deals a fresh guess at the hidden cards (see `sample`),
//! rebuilds a full game from the bot's view, reseeds the dice, and walks one
//! shared tree ("single-observer ISMCTS", open loop: tree nodes are action
//! sequences, not states, so dice and steals can differ between simulations).
//! Every node keeps a value per player, and each player picks moves by its own
//! value (max^n). Leaves are scored by a short random playout and then a
//! hand-written evaluation turned into win chances.

use hexwright_engine::action::Building;
use hexwright_engine::topology::{topology, NUM_VERTICES};
use hexwright_engine::{Action, GameState, Phase, PlayerView, Rng};

use crate::sample::sample_hidden;
use crate::{Bot, HeuristicBot};

#[derive(Clone, Debug)]
pub struct MctsConfig {
    /// Simulations per decision.
    pub iterations: u32,
    /// Exploration constant in the UCB formula.
    pub exploration: f32,
    /// Random actions played after leaving the tree, before evaluating.
    pub playout_actions: u32,
    /// Sharpness of the score-to-win-chance conversion.
    pub temperature: f32,
}

impl Default for MctsConfig {
    fn default() -> Self {
        MctsConfig {
            iterations: 1000,
            exploration: 0.7,
            playout_actions: 20,
            temperature: 1.0,
        }
    }
}

pub struct MctsBot {
    pub config: MctsConfig,
    rng: Rng,
    simple: HeuristicBot,
}

impl MctsBot {
    pub fn new(config: MctsConfig, seed: u64) -> Self {
        MctsBot {
            config,
            rng: Rng::new(seed),
            simple: HeuristicBot::new(),
        }
    }
}

struct Node {
    visits: u32,
    value: [f32; 4],
    children: Vec<(Action, usize)>,
}

impl Node {
    fn new() -> Self {
        Node {
            visits: 0,
            value: [0.0; 4],
            children: Vec::new(),
        }
    }
}

/// Actions the search considers. Player-to-player offers are left to the
/// heuristic for now (their outcome depends on other players' choices, which
/// the trade model in Milestone 4 will predict).
fn candidates(s: &GameState) -> Vec<Action> {
    let mut v = s.legal_actions();
    v.retain(|a| !matches!(a, Action::OfferTrade { .. }));
    v
}

/// Expected production in pips (city counts double), ignoring the robber's hex.
fn production(s: &GameState, p: u8) -> (f32, u32) {
    let topo = topology();
    let mut pips = 0.0;
    let mut kinds = [false; 5];
    for v in 0..NUM_VERTICES {
        if let Some((o, b)) = s.buildings[v] {
            if o != p {
                continue;
            }
            let mult = if b == Building::City { 2.0 } else { 1.0 };
            for &h in &topo.vertex_hexes[v] {
                if h == s.robber {
                    continue;
                }
                if let Some(r) = s.board.terrain[h as usize].resource() {
                    pips += mult * s.board.pips(h) as f32;
                    kinds[r.index()] = true;
                }
            }
        }
    }
    (pips, kinds.iter().filter(|&&k| k).count() as u32)
}

/// Each player's chance of winning from `s`, estimated from a hand-written score.
pub fn evaluate(s: &GameState, temperature: f32) -> [f32; 4] {
    let n = s.num_players() as usize;
    let mut out = [0.0f32; 4];
    if let Some(w) = s.winner() {
        out[w as usize] = 1.0;
        return out;
    }
    let mut scores = [0.0f32; 4];
    for (p, score) in scores.iter_mut().enumerate().take(n) {
        let ps = &s.players[p];
        let (pips, kinds) = production(s, p as u8);
        *score = s.victory_points(p as u8) as f32
            + pips * 0.09
            + kinds as f32 * 0.15
            + ps.dev_card_count() as f32 * 0.3
            + ps.hand.total().min(7) as f32 * 0.05
            + ps.knights_played as f32 * 0.1;
    }
    let max = scores[..n].iter().cloned().fold(f32::MIN, f32::max);
    let mut sum = 0.0;
    for p in 0..n {
        out[p] = ((scores[p] - max) * temperature).exp();
        sum += out[p];
    }
    for v in out.iter_mut().take(n) {
        *v /= sum;
    }
    out
}

fn playout_pick(s: &GameState, legal: &[Action], rng: &mut Rng) -> Action {
    let _ = s;
    let weight = |a: &Action| -> u32 {
        match a {
            Action::BuildCity(_) => 60,
            Action::BuildSettlement(_) => 40,
            Action::BuildRoad(_) => 4,
            Action::BuyDevCard => 15,
            Action::BankTrade { .. } => 1,
            _ => 10,
        }
    };
    let total: u32 = legal.iter().map(weight).sum();
    let mut x = rng.below(total);
    for a in legal {
        if x < weight(a) {
            return *a;
        }
        x -= weight(a);
    }
    legal[0]
}

impl MctsBot {
    fn search(&mut self, view: &PlayerView, root_legal: &[Action]) -> Action {
        let mut nodes = vec![Node::new()];
        let c = self.config.exploration;
        for _ in 0..self.config.iterations {
            let guess = sample_hidden(view, &mut self.rng);
            let mut s = view.to_state(&guess, self.rng.next_u64());
            let mut path = vec![0usize];
            let mut node = 0usize;
            loop {
                if s.is_over() {
                    break;
                }
                let legal = if node == 0 {
                    root_legal.to_vec()
                } else {
                    candidates(&s)
                };
                if legal.is_empty() {
                    break;
                }
                let actor = s.actor() as usize;
                let untried: Vec<Action> = legal
                    .iter()
                    .copied()
                    .filter(|a| !nodes[node].children.iter().any(|(b, _)| b == a))
                    .collect();
                if !untried.is_empty() {
                    let a = untried[self.rng.below(untried.len() as u32) as usize];
                    s.apply(a).expect("legal");
                    nodes.push(Node::new());
                    let id = nodes.len() - 1;
                    nodes[node].children.push((a, id));
                    path.push(id);
                    break;
                }
                let parent_visits = nodes[node].visits.max(1) as f32;
                let (a, child) = nodes[node]
                    .children
                    .iter()
                    .filter(|(a, _)| legal.contains(a))
                    .map(|&(a, id)| {
                        let n = &nodes[id];
                        let q = n.value[actor] / n.visits.max(1) as f32;
                        let u = c * (parent_visits.ln() / n.visits.max(1) as f32).sqrt();
                        (a, id, q + u)
                    })
                    .max_by(|x, y| x.2.partial_cmp(&y.2).unwrap())
                    .map(|(a, id, _)| (a, id))
                    .expect("some child is legal");
                s.apply(a).expect("legal");
                node = child;
                path.push(node);
            }
            for _ in 0..self.config.playout_actions {
                if s.is_over() {
                    break;
                }
                let legal = candidates(&s);
                let a = playout_pick(&s, &legal, &mut self.rng);
                s.apply(a).expect("legal");
            }
            let value = evaluate(&s, self.config.temperature);
            for &id in &path {
                nodes[id].visits += 1;
                for (acc, v) in nodes[id].value.iter_mut().zip(value) {
                    *acc += v;
                }
            }
        }
        nodes[0]
            .children
            .iter()
            .max_by_key(|(_, id)| nodes[*id].visits)
            .map(|(a, _)| *a)
            .unwrap_or(root_legal[0])
    }
}

impl Bot for MctsBot {
    fn name(&self) -> String {
        format!("mcts-{}", self.config.iterations)
    }

    fn act(&mut self, view: &PlayerView, legal: &[Action]) -> Action {
        // Simple or opponent-facing decisions stay with the heuristic for now.
        let simple = matches!(
            view.phase,
            Phase::Discard | Phase::TradeResponses | Phase::TradeChoosePartner
        );
        if simple || legal.len() == 1 {
            return self.simple.act(view, legal);
        }
        let mut root: Vec<Action> = legal.to_vec();
        root.retain(|a| !matches!(a, Action::OfferTrade { .. }));
        if root.is_empty() {
            return self.simple.act(view, legal);
        }
        self.search(view, &root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexwright_engine::{Config, GameState};

    #[test]
    fn search_always_returns_a_legal_action() {
        let mut g = GameState::new(Config::default(), 3);
        let cfg = MctsConfig {
            iterations: 30,
            playout_actions: 5,
            ..MctsConfig::default()
        };
        let mut bots: Vec<MctsBot> = (0..4).map(|i| MctsBot::new(cfg.clone(), i)).collect();
        let mut steps = 0;
        while !g.is_over() && steps < 1500 {
            let p = g.actor();
            let legal = g.legal_actions();
            let a = bots[p as usize].act(&g.view(p), &legal);
            assert!(legal.contains(&a), "{a:?} not legal");
            g.apply(a).unwrap();
            steps += 1;
        }
    }

    #[test]
    fn evaluation_is_a_probability_distribution() {
        let g = GameState::new(Config::default(), 4);
        let v = evaluate(&g, 1.0);
        let sum: f32 = v.iter().sum();
        assert!((sum - 1.0).abs() < 1e-4);
    }
}
