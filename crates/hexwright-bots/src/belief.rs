//! Belief tracker: a weighted set of possible hands for each opponent.
//!
//! Most of the game is public: production, builds (their cost), bank trades,
//! player trades, discards, monopolies. A good player counts cards and usually
//! knows every hand exactly. Uncertainty enters through steals the bot did not
//! take part in. Each such steal splits the victim's possible hands by which
//! card was taken (weighted by how many of each it held) and the thief's by the
//! same odds. Later evidence collapses the splits: a build proves the player had
//! the cost, an offer proves they held what they offered, a card count rules
//! out hands of the wrong size.
//!
//! Approximation: each opponent's hand is tracked on its own (no joint
//! distribution), and each list is capped at `MAX_PARTICLES` hands.

use std::collections::HashMap;

use hexwright_engine::action::Building;
use hexwright_engine::resources::{
    BANK_PER_RESOURCE, CITY_COST, DEV_CARD_COST, ROAD_COST, SETTLEMENT_COST,
};
use hexwright_engine::{DevCard, Event, PlayerId, PlayerView, Resource, ResourceSet, Rng};

const MAX_PARTICLES: usize = 128;

#[derive(Clone, Debug)]
pub struct Belief {
    me: PlayerId,
    processed: usize,
    hands: Vec<Vec<(ResourceSet, f64)>>,
    settlements_built: Vec<u8>,
    roads_built: Vec<u8>,
    free_roads: Vec<u8>,
    /// Set when evidence contradicted every tracked hand (should not happen).
    pub lost: Vec<bool>,
}

impl Belief {
    pub fn new(me: PlayerId, num_players: usize) -> Self {
        Belief {
            me,
            processed: 0,
            hands: vec![vec![(ResourceSet::EMPTY, 1.0)]; num_players],
            settlements_built: vec![0; num_players],
            roads_built: vec![0; num_players],
            free_roads: vec![0; num_players],
            lost: vec![false; num_players],
        }
    }

    /// Possible hands of `p` with their probabilities.
    pub fn hands(&self, p: PlayerId) -> &[(ResourceSet, f64)] {
        &self.hands[p as usize]
    }

    /// Expected number of each resource in `p`'s hand.
    pub fn expected(&self, p: PlayerId) -> [f64; 5] {
        let mut e = [0.0; 5];
        for (h, w) in &self.hands[p as usize] {
            for (i, x) in e.iter_mut().enumerate() {
                *x += h.0[i] as f64 * w;
            }
        }
        e
    }

    /// Probability the tracker gives to `hand` being exactly `p`'s hand.
    pub fn probability(&self, p: PlayerId, hand: &ResourceSet) -> f64 {
        self.hands[p as usize]
            .iter()
            .filter(|(h, _)| h == hand)
            .map(|(_, w)| w)
            .sum()
    }

    fn map(&mut self, p: PlayerId, f: impl Fn(ResourceSet) -> Option<ResourceSet>) {
        let pi = p as usize;
        let mut out: HashMap<ResourceSet, f64> = HashMap::new();
        for (h, w) in &self.hands[pi] {
            if let Some(n) = f(*h) {
                *out.entry(n).or_insert(0.0) += w;
            }
        }
        if out.is_empty() {
            self.lost[pi] = true;
            return;
        }
        let mut v: Vec<(ResourceSet, f64)> = out.into_iter().collect();
        v.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap()
                .then_with(|| a.0 .0.cmp(&b.0 .0))
        });
        v.truncate(MAX_PARTICLES);
        let total: f64 = v.iter().map(|x| x.1).sum();
        for x in v.iter_mut() {
            x.1 /= total;
        }
        self.hands[pi] = v;
    }

    fn add(&mut self, p: PlayerId, s: ResourceSet) {
        self.map(p, |mut h| {
            h.add(&s);
            Some(h)
        });
    }

    fn remove(&mut self, p: PlayerId, s: ResourceSet) {
        self.map(p, |mut h| {
            if h.contains(&s) {
                h.sub(&s);
                Some(h)
            } else {
                None
            }
        });
    }

    fn require(&mut self, p: PlayerId, s: ResourceSet) {
        self.map(p, |h| h.contains(&s).then_some(h));
    }

    /// The thief took one unseen card from the victim.
    fn unseen_steal(&mut self, thief: PlayerId, victim: PlayerId) {
        // Odds of each card, from the victim's possible hands.
        let mut odds = [0.0f64; 5];
        for (h, w) in &self.hands[victim as usize] {
            let t = h.total() as f64;
            if t > 0.0 {
                for (i, o) in odds.iter_mut().enumerate() {
                    *o += w * h.0[i] as f64 / t;
                }
            }
        }
        let split = |hands: &Vec<(ResourceSet, f64)>, sign: i32| -> Vec<(ResourceSet, f64)> {
            let mut out = Vec::new();
            for (h, w) in hands {
                let t = h.total() as f64;
                for r in Resource::ALL {
                    let i = r.index();
                    let (p, next) = if sign < 0 {
                        if h.0[i] == 0 || t == 0.0 {
                            continue;
                        }
                        let mut n = *h;
                        n.sub(&ResourceSet::single(r, 1));
                        (h.0[i] as f64 / t, n)
                    } else {
                        if odds[i] == 0.0 {
                            continue;
                        }
                        let mut n = *h;
                        n.add(&ResourceSet::single(r, 1));
                        (odds[i], n)
                    };
                    out.push((next, w * p));
                }
            }
            out
        };
        let v = split(&self.hands[victim as usize], -1);
        let t = split(&self.hands[thief as usize], 1);
        self.hands[victim as usize] = v;
        self.hands[thief as usize] = t;
        self.map(victim, Some);
        self.map(thief, Some);
    }

    /// Reads any new events from `view` and checks hand sizes against it.
    pub fn update(&mut self, view: &PlayerView) {
        let events = &view.events[self.processed.min(view.events.len())..];
        let events: Vec<Event> = events.to_vec();
        self.processed = view.events.len();
        for e in events {
            self.apply(&e);
        }
        for (p, info) in view.players.iter().enumerate() {
            let p = p as PlayerId;
            if p == self.me {
                self.hands[p as usize] = vec![(view.hand, 1.0)];
            } else {
                let n = info.card_count;
                self.map(p, |h| (h.total() == n).then_some(h));
            }
        }
    }

    fn apply(&mut self, e: &Event) {
        // Road Building places its roads back to back: anything else ends it.
        if !matches!(
            e,
            Event::BuiltRoad { .. }
                | Event::PlayedDevCard { .. }
                | Event::LongestRoadChanged { .. }
        ) {
            self.free_roads.iter_mut().for_each(|f| *f = 0);
        }
        match *e {
            Event::Produced { player, resources } => self.add(player, resources),
            Event::Built {
                player, building, ..
            } => match building {
                Building::Settlement => {
                    let pi = player as usize;
                    self.settlements_built[pi] += 1;
                    if self.settlements_built[pi] > 2 {
                        self.remove(player, SETTLEMENT_COST);
                    }
                }
                Building::City => self.remove(player, CITY_COST),
            },
            Event::BuiltRoad { player, .. } => {
                let pi = player as usize;
                self.roads_built[pi] += 1;
                if self.roads_built[pi] <= 2 {
                    // Setup roads are free.
                } else if self.free_roads[pi] > 0 {
                    self.free_roads[pi] -= 1;
                } else {
                    self.remove(player, ROAD_COST);
                }
            }
            Event::BoughtDevCard { player, .. } => self.remove(player, DEV_CARD_COST),
            Event::PlayedDevCard { player, card } => {
                if card == DevCard::RoadBuilding {
                    self.free_roads[player as usize] = 2;
                }
            }
            Event::YearOfPlenty { player, resources } => self.add(player, resources),
            Event::Monopoly {
                player,
                resource,
                taken,
            } => {
                for o in 0..self.hands.len() as PlayerId {
                    if o != player {
                        self.map(o, |mut h| {
                            h.set(resource, 0);
                            Some(h)
                        });
                    }
                }
                self.add(player, ResourceSet::single(resource, taken));
            }
            Event::ResourceCountKnown {
                player,
                resource,
                count,
            } => self.map(player, |mut h| {
                h.set(resource, count);
                Some(h)
            }),
            Event::Discarded { player, resource } => {
                self.remove(player, ResourceSet::single(resource, 1))
            }
            Event::Stole {
                thief,
                victim,
                resource: Some(r),
            } => {
                self.remove(victim, ResourceSet::single(r, 1));
                self.add(thief, ResourceSet::single(r, 1));
            }
            Event::Stole {
                thief,
                victim,
                resource: None,
            } => self.unseen_steal(thief, victim),
            Event::BankTraded { player, gave, got } => {
                self.remove(player, gave);
                self.add(player, ResourceSet::single(got, 1));
            }
            Event::TradeOffered { player, give, .. } => self.require(player, give),
            Event::Traded {
                offerer,
                partner,
                gave,
                got,
            } => {
                self.remove(offerer, gave);
                self.add(offerer, got);
                self.remove(partner, got);
                self.add(partner, gave);
            }
            _ => {}
        }
    }

    /// Deals a full set of opponent hands from the belief that also adds up to
    /// the cards known to be outside the bank and my hand. Returns None when no
    /// consistent deal was found in a few tries.
    pub fn sample_hands(&self, view: &PlayerView, rng: &mut Rng) -> Option<Vec<ResourceSet>> {
        let mut pool = [0i32; 5];
        for r in Resource::ALL {
            pool[r.index()] =
                BANK_PER_RESOURCE as i32 - view.bank.get(r) as i32 - view.hand.get(r) as i32;
        }
        for _ in 0..32 {
            let mut hands = vec![ResourceSet::EMPTY; self.hands.len()];
            let mut sum = [0i32; 5];
            for (p, out) in hands.iter_mut().enumerate() {
                if p == self.me as usize {
                    continue;
                }
                let mut x = rng.below(1 << 30) as f64 / (1u64 << 30) as f64;
                let list = &self.hands[p];
                let mut pick = list[list.len() - 1].0;
                for (h, w) in list {
                    if x < *w {
                        pick = *h;
                        break;
                    }
                    x -= w;
                }
                *out = pick;
                for (acc, n) in sum.iter_mut().zip(pick.0) {
                    *acc += n as i32;
                }
            }
            if sum == pool {
                return Some(hands);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bot, HeuristicBot, WeightedRandomBot};
    use hexwright_engine::{Config, GameState};

    /// Plays games and checks every tracker against the truth after every action.
    fn run(seed: u64, games: u64) -> (f64, f64, u64) {
        let (mut prob_sum, mut exact, mut checks) = (0.0, 0.0, 0u64);
        for g_seed in seed..seed + games {
            let mut g = GameState::new(Config::default(), g_seed);
            let mut bots: Vec<Box<dyn Bot>> = vec![
                Box::new(HeuristicBot::new()),
                Box::new(WeightedRandomBot::new(g_seed)),
                Box::new(HeuristicBot::new()),
                Box::new(WeightedRandomBot::new(g_seed + 1)),
            ];
            let mut beliefs: Vec<Belief> = (0..4).map(|p| Belief::new(p, 4)).collect();
            while !g.is_over() && g.turn < 400 {
                let p = g.actor();
                let legal = g.legal_actions();
                let a = bots[p as usize].act(&g.view(p), &legal);
                g.apply(a).unwrap();
                for me in 0..4u8 {
                    let b = &mut beliefs[me as usize];
                    b.update(&g.view(me));
                    for o in 0..4u8 {
                        let truth = g.players[o as usize].hand;
                        let pr = b.probability(o, &truth);
                        assert!(!b.lost[o as usize], "seat {me} lost track of seat {o}");
                        assert!(pr > 0.0, "seat {me} ruled out seat {o}'s real hand {truth}");
                        if o != me {
                            prob_sum += pr;
                            if pr > 0.999 {
                                exact += 1.0;
                            }
                            checks += 1;
                        }
                    }
                }
            }
        }
        (prob_sum / checks as f64, exact / checks as f64, checks)
    }

    #[test]
    fn tracker_never_rules_out_the_real_hand() {
        let (avg, exact, n) = run(1, 6);
        eprintln!(
            "avg probability on the true hand {avg:.3}, exactly known {exact:.3}, over {n} checks"
        );
        assert!(avg > 0.5);
    }
}
