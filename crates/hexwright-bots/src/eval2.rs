//! A richer position score for the search's leaves (version 2).
//!
//! Version 1 scored victory points, raw pips, resource variety, dev cards and
//! hand size. Version 2 adds what strong players look at between builds:
//! production weighted by how scarce each resource is on this board, where the
//! player can still expand to, harbours that match production, what the hand
//! can build right now, and how close the road and army races are.
//! Everything is in victory-point units.

use hexwright_engine::resources::{CITY_COST, DEV_CARD_COST, SETTLEMENT_COST};
use hexwright_engine::topology::{topology, NUM_VERTICES};
use hexwright_engine::{Building, GameState, Harbor, PlayerId, Resource};

#[derive(Clone, Debug)]
pub struct Weights {
    pub production: f32,
    pub variety: f32,
    pub expansion: f32,
    pub harbor: f32,
    pub can_build: f32,
    pub hand: f32,
    pub dev_card: f32,
    pub race: f32,
    /// Cost per card expected to be lost to a 7 when holding over the limit.
    pub seven: f32,
    /// Per-card value of unplayed dev cards (knight, road building, year of
    /// plenty, monopoly, victory point). None: every card is worth `dev_card`.
    pub dev_values: Option<[f32; 5]>,
}

impl Default for Weights {
    fn default() -> Self {
        Weights {
            production: 0.10,
            variety: 0.15,
            expansion: 0.035,
            harbor: 0.02,
            can_build: 0.25,
            hand: 0.04,
            dev_card: 0.3,
            race: 0.4,
            seven: 0.0,
            dev_values: None,
        }
    }
}

/// Pips of every resource on the board (robber ignored): scarcer resources are worth more.
fn scarcity(s: &GameState) -> [f32; 5] {
    let mut total = [0f32; 5];
    for h in 0..s.board.terrain.len() {
        if let Some(r) = s.board.terrain[h].resource() {
            total[r.index()] += s.board.pips(h as u8) as f32;
        }
    }
    let mean = total.iter().sum::<f32>() / 5.0;
    total.map(|t| (mean / t.max(1.0)).sqrt())
}

fn spot_pips(s: &GameState, v: usize, value: &[f32; 5]) -> f32 {
    topology().vertex_hexes[v]
        .iter()
        .filter_map(|&h| {
            let r = s.board.terrain[h as usize].resource()?;
            Some(s.board.pips(h) as f32 * value[r.index()])
        })
        .sum()
}

fn free_spot(s: &GameState, v: usize) -> bool {
    s.buildings[v].is_none()
        && topology().vertex_neighbors[v]
            .iter()
            .all(|&n| s.buildings[n as usize].is_none())
}

/// Value of the best two settlement spots `p` can reach within two new roads.
fn expansion(s: &GameState, p: PlayerId, value: &[f32; 5]) -> f32 {
    if s.players[p as usize].settlements_left == 0 {
        return 0.0;
    }
    let topo = topology();
    // Distance in new roads from p's network; blocked by other players' buildings.
    let mut dist = [u8::MAX; NUM_VERTICES];
    let mut frontier = Vec::new();
    for (v, d) in dist.iter_mut().enumerate() {
        let own_building = matches!(s.buildings[v], Some((o, _)) if o == p);
        let own_road = topo.vertex_edges[v]
            .iter()
            .any(|&e| s.roads[e as usize] == Some(p));
        if own_building || own_road {
            *d = 0;
            frontier.push(v);
        }
    }
    for step in 1..=2u8 {
        let mut next = Vec::new();
        for &v in &frontier {
            if matches!(s.buildings[v], Some((o, _)) if o != p) {
                continue; // cannot build through an opponent's building
            }
            for &e in &topo.vertex_edges[v] {
                if s.roads[e as usize].is_some_and(|o| o != p) {
                    continue;
                }
                let w = topo.other_end(e, v as u8) as usize;
                if dist[w] == u8::MAX {
                    dist[w] = step;
                    next.push(w);
                }
            }
        }
        frontier = next;
    }
    let mut spots: Vec<f32> = (0..NUM_VERTICES)
        .filter(|&v| dist[v] <= 2 && free_spot(s, v))
        .map(|v| spot_pips(s, v, value) * if dist[v] == 0 { 1.0 } else { 0.8 })
        .collect();
    spots.sort_by(|a, b| b.partial_cmp(a).unwrap());
    spots.iter().take(2).sum()
}

pub fn score(s: &GameState, p: PlayerId, w: &Weights) -> f32 {
    let topo = topology();
    let ps = &s.players[p as usize];
    let scarce = scarcity(s);
    let mut prod = [0f32; 5];
    let mut harbors = (false, [false; 5]);
    for v in 0..NUM_VERTICES {
        let Some((o, b)) = s.buildings[v] else {
            continue;
        };
        if o != p {
            continue;
        }
        let mult = if b == Building::City { 2.0 } else { 1.0 };
        for &h in &topo.vertex_hexes[v] {
            if h == s.robber {
                continue;
            }
            if let Some(r) = s.board.terrain[h as usize].resource() {
                prod[r.index()] += mult * s.board.pips(h) as f32;
            }
        }
        match s.board.vertex_harbor[v] {
            Some(Harbor::Generic) => harbors.0 = true,
            Some(Harbor::Special(r)) => harbors.1[r.index()] = true,
            None => {}
        }
    }
    let production: f32 = prod.iter().zip(scarce).map(|(x, k)| x * k).sum();
    let kinds = prod.iter().filter(|&&x| x > 0.0).count() as f32;
    let harbor: f32 = Resource::ALL
        .iter()
        .map(|r| {
            let i = r.index();
            if harbors.1[i] {
                prod[i]
            } else if harbors.0 {
                prod[i] / 3.0
            } else {
                0.0
            }
        })
        .sum::<f32>();
    let hand = ps.hand;
    let can = |c| hand.contains(&c) as u8 as f32;
    let can_build =
        (can(CITY_COST) * 1.2 + can(SETTLEMENT_COST) + can(DEV_CARD_COST) * 0.4).min(1.6);
    // Races: progress towards stealing a 2-point bonus that someone else holds.
    let mut race = 0.0;
    let my_road = ps.longest_road as f32;
    match s.longest_road_holder {
        Some(h) if h != p => {
            let theirs = s.players[h as usize].longest_road as f32;
            race += (1.0 - (theirs + 1.0 - my_road).max(0.0) / 4.0).max(0.0);
        }
        None => race += (my_road / 5.0).min(1.0) * 0.5,
        _ => {}
    }
    let knights = ps.knights_played as f32;
    match s.largest_army_holder {
        Some(h) if h != p => {
            let theirs = s.players[h as usize].knights_played as f32;
            race += (1.0 - (theirs + 1.0 - knights).max(0.0) / 3.0).max(0.0);
        }
        None => race += (knights / 3.0).min(1.0) * 0.5,
        _ => {}
    }
    let mut seven = 0.0;
    let limit = s.config.discard_limit as u32;
    if hand.total() > limit {
        let n = s.num_players();
        let mut rolls = ((p + n - s.current) % n) as i32 + 1 - s.has_rolled() as i32;
        if rolls <= 0 {
            rolls = n as i32;
        }
        seven = (1.0 - (5.0f32 / 6.0).powi(rolls)) * (hand.total() / 2) as f32;
    }
    s.victory_points(p) as f32 - w.seven * seven
        + w.production * production
        + w.variety * kinds
        + w.expansion * expansion(s, p, &scarce)
        + w.harbor * harbor
        + w.can_build * can_build
        + w.hand * hand.total().min(7) as f32
        + match w.dev_values {
            None => w.dev_card * ps.dev_card_count() as f32,
            Some(values) => (0..5)
                .map(|i| (ps.dev_cards[i] + ps.new_dev_cards[i]) as f32 * values[i])
                .sum(),
        }
        + w.race * race
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexwright_engine::{Config, GameState};

    #[test]
    fn score_is_finite_and_rewards_points() {
        let mut g = GameState::new(Config::default(), 3);
        let w = Weights::default();
        let mut rng = hexwright_engine::Rng::new(5);
        for _ in 0..400 {
            if g.is_over() {
                break;
            }
            let legal = g.legal_actions();
            let a = legal[rng.below(legal.len() as u32) as usize];
            g.apply(a).unwrap();
            for p in 0..4 {
                assert!(score(&g, p, &w).is_finite());
            }
        }
        // Victory points dominate: the score never trails points by more than it can add.
        for p in 0..4 {
            assert!(score(&g, p, &w) >= g.victory_points(p) as f32);
        }
    }
}
