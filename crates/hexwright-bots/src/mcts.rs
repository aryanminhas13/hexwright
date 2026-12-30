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
use hexwright_engine::{
    Action, Event, GameState, Phase, PlayerId, PlayerView, Resource, ResourceSet, Rng,
};

use crate::belief::Belief;
use crate::sample::sample_hidden_with;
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
    /// Deal opponents' hands from the belief tracker instead of uniformly.
    pub use_belief: bool,
    /// Search player-to-player trades (offers, answers, partner choice).
    pub trades: bool,
    /// Expert rules from Aryan: price in the risk of a 7 when holding more than
    /// the discard limit, buy dev cards to get under it, and rob the player most
    /// likely to hold the card that completes a city or settlement.
    pub strategy: bool,
    /// Score leaves with the richer version-2 evaluation (see `eval2`).
    pub eval2: bool,
    /// Chance (0-100) that a playout move comes from the rule-based bot rather
    /// than the weighted-random policy.
    pub guided: u8,
    /// Generate trade offers the way MLC players trade (see `mlc_offers`).
    pub mlc_trades: bool,
    /// Do not rob a recent trade partner when someone else can be robbed.
    pub protect_partners: bool,
    /// Never trade with someone within 2 points of winning (video advice).
    pub no_feed_leader: bool,
    /// Keep knights for a real unblock or the army race (video advice).
    pub hold_knights: bool,
}

impl Default for MctsConfig {
    fn default() -> Self {
        MctsConfig {
            iterations: 1000,
            exploration: 0.7,
            playout_actions: 20,
            temperature: 1.0,
            use_belief: false,
            trades: false,
            strategy: false,
            eval2: false,
            guided: 0,
            mlc_trades: false,
            protect_partners: false,
            no_feed_leader: false,
            hold_knights: false,
        }
    }
}

pub struct MctsBot {
    pub config: MctsConfig,
    rng: Rng,
    simple: HeuristicBot,
    belief: Option<Belief>,
    pub weights: crate::eval2::Weights,
}

impl MctsBot {
    pub fn new(config: MctsConfig, seed: u64) -> Self {
        MctsBot {
            config,
            rng: Rng::new(seed),
            simple: HeuristicBot::new(),
            belief: None,
            weights: crate::eval2::Weights::default(),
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

/// Actions the search considers. The engine only lists one-for-one offers;
/// here offers are generated around what the player is short of: one-for-one
/// and, since the player on turn usually has to pay more, two-for-one.
fn candidates(s: &GameState, trades: bool, mlc: bool) -> Vec<Action> {
    let mut v = s.legal_actions();
    v.retain(|a| !matches!(a, Action::OfferTrade { .. }));
    if trades && s.phase == Phase::Main {
        if mlc {
            v.extend(mlc_offers(s));
        } else {
            v.extend(useful_offers(s));
        }
    }
    v
}

/// Offers shaped by the 600 completed trades in 23 Major League Catan games:
/// - 45% were one card for one card, and 39% let the player on turn build
///   something straight away, so offers target builds one or two cards away;
/// - 38% had the player on turn receive more cards than it gave. The partner
///   in those trades held more than 7 cards almost half the time (12% in
///   even trades): it was shedding cards before a 7. So ask for two cards for
///   one when an opponent is over the discard limit;
/// - 12% had the player on turn pay extra, usually when it held too many itself.
pub fn mlc_offers(s: &GameState) -> Vec<Action> {
    use hexwright_engine::resources::{CITY_COST, DEV_CARD_COST, ROAD_COST, SETTLEMENT_COST};
    let me = s.actor();
    let hand = s.players[me as usize].hand;
    let limit = s.config.discard_limit as u32;
    let heavy_opponent =
        (0..s.num_players()).any(|o| o != me && s.players[o as usize].hand.total() > limit);
    let heavy_me = hand.total() > limit;
    let mut out: Vec<Action> = Vec::new();
    let push = |give: ResourceSet, want: ResourceSet, out: &mut Vec<Action>| {
        let a = Action::OfferTrade { give, want };
        if !out.contains(&a) && s.check(&a).is_ok() {
            out.push(a);
        }
    };
    for cost in [CITY_COST, SETTLEMENT_COST, DEV_CARD_COST, ROAD_COST] {
        let mut missing = ResourceSet::EMPTY;
        let mut spare = ResourceSet::EMPTY;
        for r in Resource::ALL {
            let (have, need) = (hand.get(r), cost.get(r));
            missing.set(r, need.saturating_sub(have));
            spare.set(r, have.saturating_sub(need));
        }
        let gap = missing.total();
        if gap == 0 || gap > 2 {
            continue;
        }
        let wanted: Vec<Resource> = Resource::ALL
            .into_iter()
            .filter(|&r| missing.get(r) > 0)
            .collect();
        for give in Resource::ALL.into_iter().filter(|&r| spare.get(r) > 0) {
            for &w in &wanted {
                push(
                    ResourceSet::single(give, 1),
                    ResourceSet::single(w, 1),
                    &mut out,
                );
                if heavy_me && spare.get(give) >= 2 {
                    push(
                        ResourceSet::single(give, 2),
                        ResourceSet::single(w, 1),
                        &mut out,
                    );
                }
            }
            if heavy_opponent && gap == 2 {
                push(ResourceSet::single(give, 1), missing, &mut out);
            }
        }
        if out.len() >= 8 {
            break;
        }
    }
    out.truncate(8);
    out
}

fn useful_offers(s: &GameState) -> Vec<Action> {
    use hexwright_engine::resources::{CITY_COST, DEV_CARD_COST, SETTLEMENT_COST};
    let hand = s.players[s.actor() as usize].hand;
    let mut short = [false; 5];
    for cost in [SETTLEMENT_COST, CITY_COST, DEV_CARD_COST] {
        let missing: u32 = Resource::ALL
            .iter()
            .map(|&r| cost.get(r).saturating_sub(hand.get(r)) as u32)
            .sum();
        if missing == 1 {
            for r in Resource::ALL {
                if hand.get(r) < cost.get(r) {
                    short[r.index()] = true;
                }
            }
        }
    }
    let mut out = Vec::new();
    for want in Resource::ALL.into_iter().filter(|r| short[r.index()]) {
        for give in Resource::ALL
            .into_iter()
            .filter(|&r| r != want && !short[r.index()])
        {
            for n in 1..=2u8 {
                if hand.get(give) >= n {
                    let a = Action::OfferTrade {
                        give: ResourceSet::single(give, n),
                        want: ResourceSet::single(want, 1),
                    };
                    if s.check(&a).is_ok() {
                        out.push(a);
                    }
                }
            }
        }
    }
    out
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
    evaluate_with(s, temperature, false)
}

/// Chance that a 7 is rolled before `p` next rolls, from the current position.
fn seven_risk(s: &GameState, p: u8) -> f32 {
    let n = s.num_players();
    // Rolls still to come before p's own next roll (p's own roll counts: a 7 then
    // still makes p discard).
    let ahead = (p + n - s.current) % n;
    let mut rolls = ahead as i32 + 1;
    if s.has_rolled() {
        rolls -= 1;
    }
    if rolls <= 0 {
        rolls = n as i32;
    }
    1.0 - (5.0f32 / 6.0).powi(rolls)
}

/// Win chances from the version-2 score (softmax, like `evaluate`).
pub fn evaluate_v2(s: &GameState, temperature: f32, w: &crate::eval2::Weights) -> [f32; 4] {
    let n = s.num_players() as usize;
    let mut out = [0.0f32; 4];
    if let Some(win) = s.winner() {
        out[win as usize] = 1.0;
        return out;
    }
    let mut scores = [0.0f32; 4];
    for (p, score) in scores.iter_mut().enumerate().take(n) {
        *score = crate::eval2::score(s, p as u8, w);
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

pub fn evaluate_with(s: &GameState, temperature: f32, strategy: bool) -> [f32; 4] {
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
        if strategy {
            let hand = ps.hand.total();
            let limit = s.config.discard_limit as u32;
            if hand > limit {
                // Expected cards lost to a 7, each worth about a quarter of a build.
                *score -= seven_risk(s, p as u8) * (hand / 2) as f32 * 0.2;
            }
        }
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

fn playout_pick(s: &GameState, legal: &[Action], rng: &mut Rng, strategy: bool) -> Action {
    // Over the discard limit with nothing better to build: a dev card banks
    // three cards safely (Aryan's rule for road players).
    let heavy =
        strategy && s.players[s.actor() as usize].hand.total() > s.config.discard_limit as u32;
    let weight = |a: &Action| -> u32 {
        match a {
            Action::BuyDevCard if heavy => 45,
            Action::EndTurn if heavy => 2,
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

/// Players `view.me` traded with during the last `turns` turns.
fn recent_partners(view: &PlayerView, turns: usize) -> Vec<PlayerId> {
    let mut out = Vec::new();
    let mut ended = 0;
    for e in view.events.iter().rev() {
        match *e {
            Event::TurnEnded { .. } => {
                ended += 1;
                if ended > turns {
                    break;
                }
            }
            Event::Traded {
                offerer, partner, ..
            } => {
                if offerer == view.me {
                    out.push(partner);
                } else if partner == view.me {
                    out.push(offerer);
                }
            }
            _ => {}
        }
    }
    out
}

/// The one resource `hand` lacks to afford a city or settlement, if it is
/// exactly one card short of either (city first: it is the bigger move).
pub fn one_card_short(hand: &hexwright_engine::ResourceSet) -> Option<hexwright_engine::Resource> {
    use hexwright_engine::resources::{CITY_COST, SETTLEMENT_COST};
    use hexwright_engine::Resource;
    for cost in [CITY_COST, SETTLEMENT_COST] {
        let missing: Vec<(Resource, u8)> = Resource::ALL
            .iter()
            .map(|&r| (r, cost.get(r).saturating_sub(hand.get(r))))
            .filter(|&(_, m)| m > 0)
            .collect();
        if let [(r, 1)] = missing[..] {
            return Some(r);
        }
    }
    None
}

impl MctsBot {
    /// Aryan's robber rule: one card off a big move, rob whoever on the chosen
    /// hex most likely holds that card.
    fn rob_for_missing_card(&self, view: &PlayerView, legal: &[Action], hex: u8) -> Option<Action> {
        let need = one_card_short(&view.hand)?;
        let belief = self.belief.as_ref()?;
        legal
            .iter()
            .filter_map(|a| match *a {
                Action::MoveRobber {
                    hex: h,
                    victim: Some(v),
                } if h == hex => Some(v),
                _ => None,
            })
            .map(|v| {
                let cards = view.players[v as usize].card_count.max(1) as f64;
                (v, belief.expected(v)[need as usize] / cards)
            })
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
            .filter(|&(_, p)| p > 0.0)
            .map(|(v, _)| Action::MoveRobber {
                hex,
                victim: Some(v),
            })
    }

    fn search(&mut self, view: &PlayerView, root_legal: &[Action]) -> Action {
        let mut nodes = vec![Node::new()];
        let c = self.config.exploration;
        for _ in 0..self.config.iterations {
            let hands = match &self.belief {
                Some(b) if self.config.use_belief => b.sample_hands(view, &mut self.rng),
                _ => None,
            };
            let guess = sample_hidden_with(view, &mut self.rng, hands);
            let mut s = view.to_state(&guess, self.rng.next_u64());
            let mut path = vec![0usize];
            let mut node = 0usize;
            loop {
                if s.is_over() {
                    break;
                }
                let legal = if node == 0 {
                    // Some root actions depend on hidden cards (for example confirming a
                    // trade with a partner whose guessed hand no longer covers it), so keep
                    // only those legal in this guess. This is standard ISMCTS.
                    root_legal
                        .iter()
                        .copied()
                        .filter(|a| s.check(a).is_ok())
                        .collect()
                } else {
                    candidates(&s, self.config.trades, self.config.mlc_trades)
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
                let legal = candidates(&s, self.config.trades, self.config.mlc_trades);
                let a = if self.config.guided > 0 && self.rng.below(100) < self.config.guided as u32
                {
                    let view = s.view(s.actor());
                    self.simple.act(&view, &legal)
                } else {
                    playout_pick(&s, &legal, &mut self.rng, self.config.strategy)
                };
                s.apply(a).expect("legal");
            }
            let value = if self.config.eval2 {
                evaluate_v2(&s, self.config.temperature, &self.weights)
            } else {
                evaluate_with(&s, self.config.temperature, self.config.strategy)
            };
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
        if self.config.use_belief {
            let b = self
                .belief
                .get_or_insert_with(|| Belief::new(view.me, view.players.len()));
            b.update(view);
        }
        // Discards stay with the heuristic; trade decisions too unless trades are searched.
        let simple = match view.phase {
            Phase::Discard => true,
            Phase::TradeResponses | Phase::TradeChoosePartner => !self.config.trades,
            _ => false,
        };
        if simple || legal.len() == 1 {
            return self.simple.act(view, legal);
        }
        let mut root: Vec<Action> = legal.to_vec();
        root.retain(|a| !matches!(a, Action::OfferTrade { .. }));
        if self.config.protect_partners && view.phase == Phase::MoveRobber {
            // MLC players rarely rob someone they just traded with (19% of the
            // next steals vs about 33% by chance): keep that goodwill.
            // Aryan: such promises hold about 90% of the time, unless the
            // partner is far in the lead or about to win.
            let vp = |p: PlayerId| view.players[p as usize].public_victory_points as i32;
            let best_other = |p: PlayerId| {
                (0..view.players.len() as PlayerId)
                    .filter(|&o| o != p)
                    .map(vp)
                    .max()
                    .unwrap_or(0)
            };
            let partners: Vec<PlayerId> = recent_partners(view, 8)
                .into_iter()
                .filter(|&p| vp(p) < view.points_to_win as i32 - 2 && vp(p) - best_other(p) < 2)
                .collect();
            let safe: Vec<Action> = root
                .iter()
                .copied()
                .filter(|a| !matches!(a, Action::MoveRobber { victim: Some(v), .. } if partners.contains(v)))
                .collect();
            if safe.iter().any(|a| {
                matches!(
                    a,
                    Action::MoveRobber {
                        victim: Some(_),
                        ..
                    }
                )
            }) {
                root = safe;
            }
        }
        let near_win = |p: PlayerId| {
            view.players[p as usize].public_victory_points as i32 >= view.points_to_win as i32 - 2
        };
        if self.config.no_feed_leader {
            if view.phase == Phase::TradeResponses {
                if let Some(t) = &view.trade {
                    if near_win(t.from) {
                        root.retain(|a| !matches!(a, Action::RespondToTrade { accept: true }));
                    }
                }
            }
            if view.phase == Phase::TradeChoosePartner {
                let ok: Vec<Action> = root
                    .iter()
                    .copied()
                    .filter(|a| !matches!(a, Action::ConfirmTrade(p) if near_win(*p)))
                    .collect();
                if !ok.is_empty() {
                    root = ok;
                }
            }
        }
        if self.config.hold_knights && view.phase == Phase::Main {
            let topo = hexwright_engine::topology::topology();
            let robbed = topo.hex_vertices[view.robber as usize]
                .iter()
                .any(|&v| matches!(view.buildings[v as usize], Some((o, _)) if o == view.me));
            let mine = view.players[view.me as usize].knights_played;
            let best = view
                .players
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != view.me as usize)
                .map(|(_, p)| p.knights_played)
                .max()
                .unwrap_or(0);
            // Play to take largest army (or to stay ahead of a challenger).
            let race = mine + 1 >= 3 && mine + 1 > best && mine <= best + 1;
            if !robbed && !race {
                root.retain(|a| !matches!(a, Action::PlayKnight));
            }
        }
        if self.config.trades && view.phase == Phase::Main {
            let guess = crate::sample::sample_hidden(view, &mut self.rng);
            let s = view.to_state(&guess, 0);
            if self.config.mlc_trades {
                root.extend(mlc_offers(&s));
            } else {
                root.extend(useful_offers(&s));
            }
        }
        if root.is_empty() {
            return self.simple.act(view, legal);
        }
        let chosen = self.search(view, &root);
        if self.config.strategy {
            if let Action::MoveRobber {
                hex,
                victim: Some(_),
            } = chosen
            {
                if let Some(better) = self.rob_for_missing_card(view, legal, hex) {
                    return better;
                }
            }
        }
        chosen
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
    fn mlc_offers_are_legal_and_target_builds() {
        let mut g = GameState::new(Config::default(), 21);
        let mut rng = hexwright_engine::Rng::new(9);
        let mut seen = 0;
        for _ in 0..3000 {
            if g.is_over() {
                break;
            }
            if g.phase == Phase::Main {
                for a in mlc_offers(&g) {
                    assert!(g.check(&a).is_ok());
                    seen += 1;
                }
            }
            let legal = g.legal_actions();
            let a = legal[rng.below(legal.len() as u32) as usize];
            g.apply(a).unwrap();
        }
        assert!(seen > 0);
    }

    #[test]
    fn one_card_short_finds_the_missing_card() {
        use hexwright_engine::{Resource, ResourceSet};
        // Two grain and two ore: one ore short of a city.
        let mut h = ResourceSet::single(Resource::Grain, 2);
        h.add(&ResourceSet::single(Resource::Ore, 2));
        assert_eq!(one_card_short(&h), Some(Resource::Ore));
        // Brick, lumber, wool: one grain short of a settlement.
        let mut h = ResourceSet::single(Resource::Brick, 1);
        h.add(&ResourceSet::single(Resource::Lumber, 1));
        h.add(&ResourceSet::single(Resource::Wool, 1));
        assert_eq!(one_card_short(&h), Some(Resource::Grain));
        assert_eq!(one_card_short(&ResourceSet::EMPTY), None);
    }

    #[test]
    fn trading_search_returns_legal_actions() {
        let mut g = GameState::new(Config::default(), 8);
        let cfg = MctsConfig {
            iterations: 30,
            playout_actions: 5,
            use_belief: true,
            trades: true,
            ..MctsConfig::default()
        };
        let mut bots: Vec<MctsBot> = (0..4).map(|i| MctsBot::new(cfg.clone(), i)).collect();
        let mut offers = 0;
        let mut steps = 0;
        while !g.is_over() && steps < 1500 {
            let p = g.actor();
            let legal = g.legal_actions();
            let a = bots[p as usize].act(&g.view(p), &legal);
            assert!(g.check(&a).is_ok(), "{a:?} not legal");
            if matches!(a, Action::OfferTrade { .. }) {
                offers += 1;
            }
            g.apply(a).unwrap();
            steps += 1;
        }
        eprintln!("{offers} offers in {steps} actions");
    }

    #[test]
    fn evaluation_is_a_probability_distribution() {
        let g = GameState::new(Config::default(), 4);
        let v = evaluate(&g, 1.0);
        let sum: f32 = v.iter().sum();
        assert!((sum - 1.0).abs() < 1e-4);
    }
}
