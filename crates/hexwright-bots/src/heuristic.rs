//! A rule-based bot with a hand-written evaluation. It is the baseline the
//! search bot has to beat, and later the search bot's leaf evaluator.

use hexwright_engine::action::Building;
use hexwright_engine::board::Harbor;
use hexwright_engine::resources::{CITY_COST, ROAD_COST, SETTLEMENT_COST};
use hexwright_engine::topology::{topology, EdgeId, VertexId, NUM_VERTICES};
use hexwright_engine::{Action, Phase, PlayerView, Resource, ResourceSet};

use crate::Bot;

/// How much a pip of each resource is worth when choosing spots
/// (brick, lumber, wool, grain, ore).
const RESOURCE_WEIGHT: [f32; 5] = [1.1, 1.1, 0.8, 1.0, 1.05];

#[derive(Default)]
pub struct HeuristicBot {
    last_offer_turn: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Goal {
    Settlement,
    City,
    Road,
}

impl HeuristicBot {
    pub fn new() -> Self {
        Self::default()
    }
}

fn pips_of_hex(view: &PlayerView, h: u8) -> f32 {
    view.board.pips(h) as f32
}

/// Expected cards per 36 rolls, by resource, for player `p`.
fn production(view: &PlayerView, p: u8) -> [f32; 5] {
    let topo = topology();
    let mut prod = [0.0; 5];
    for v in 0..NUM_VERTICES {
        if let Some((o, b)) = view.buildings[v] {
            if o != p {
                continue;
            }
            let mult = if b == Building::City { 2.0 } else { 1.0 };
            for &h in &topo.vertex_hexes[v] {
                if h == view.robber {
                    continue;
                }
                if let Some(r) = view.board.terrain[h as usize].resource() {
                    prod[r.index()] += mult * pips_of_hex(view, h);
                }
            }
        }
    }
    prod
}

fn is_open(view: &PlayerView, v: VertexId) -> bool {
    view.buildings[v as usize].is_none()
        && topology().vertex_neighbors[v as usize]
            .iter()
            .all(|&n| view.buildings[n as usize].is_none())
}

fn touches_my_road(view: &PlayerView, v: VertexId) -> bool {
    topology().vertex_edges[v as usize]
        .iter()
        .any(|&e| view.roads[e as usize] == Some(view.me))
}

/// Value of a corner for `me`: weighted pips, bonus for resources I lack, harbour.
fn spot_value(view: &PlayerView, v: VertexId, prod: &[f32; 5]) -> f32 {
    let topo = topology();
    let mut value = 0.0;
    let mut kinds = 0;
    for &h in &topo.vertex_hexes[v as usize] {
        if let Some(r) = view.board.terrain[h as usize].resource() {
            let pips = pips_of_hex(view, h);
            let scarcity = if prod[r.index()] == 0.0 { 1.4 } else { 1.0 };
            value += pips * RESOURCE_WEIGHT[r.index()] * scarcity;
            kinds += 1;
        }
    }
    value += kinds as f32 * 0.5;
    if let Some(h) = view.board.vertex_harbor[v as usize] {
        value += match h {
            Harbor::Generic => 1.0,
            Harbor::Special(r) => 0.3 * prod[r.index()].min(10.0),
        };
    }
    value
}

/// Corners where I could build a settlement now (ignoring cost).
fn reachable_spots(view: &PlayerView) -> Vec<VertexId> {
    (0..NUM_VERTICES as VertexId)
        .filter(|&v| is_open(view, v) && touches_my_road(view, v))
        .collect()
}

/// How good a road is: the best open spot within one more step of its far end.
fn road_value(view: &PlayerView, e: EdgeId, prod: &[f32; 5]) -> f32 {
    let topo = topology();
    let mut best = 0.0f32;
    for w in topo.edge_vertices[e as usize] {
        let mut cands = vec![w];
        cands.extend(topo.vertex_neighbors[w as usize].iter().copied());
        for c in cands {
            if is_open(view, c) && !touches_my_road(view, c) {
                let near = if c == w { 1.0 } else { 0.75 };
                best = best.max(spot_value(view, c, prod) * near);
            }
        }
    }
    best
}

fn missing(hand: &ResourceSet, cost: &ResourceSet) -> ResourceSet {
    let mut m = ResourceSet::EMPTY;
    for r in Resource::ALL {
        m.set(r, cost.get(r).saturating_sub(hand.get(r)));
    }
    m
}

fn best_by<T: Copy>(items: impl Iterator<Item = T>, f: impl Fn(T) -> f32) -> Option<T> {
    items
        .map(|x| (x, f(x)))
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
        .map(|(x, _)| x)
}

impl HeuristicBot {
    fn goal(&self, view: &PlayerView) -> (Goal, ResourceSet) {
        let settlements_on_board = view
            .buildings
            .iter()
            .flatten()
            .filter(|b| **b == (view.me, Building::Settlement))
            .count();
        // Five settlement pieces; upgrading to a city returns one.
        let settlements_left = 5 - settlements_on_board;
        if settlements_left > 0 && !reachable_spots(view).is_empty() {
            (Goal::Settlement, SETTLEMENT_COST)
        } else if settlements_on_board > 0 {
            (Goal::City, CITY_COST)
        } else {
            (Goal::Road, ROAD_COST)
        }
    }

    fn main_phase(&mut self, view: &PlayerView, legal: &[Action]) -> Action {
        let prod = production(view, view.me);
        let topo = topology();

        if let Some(a) = best_by(
            legal
                .iter()
                .filter(|a| matches!(a, Action::BuildCity(_)))
                .copied(),
            |a| match a {
                Action::BuildCity(v) => topo.vertex_hexes[v as usize]
                    .iter()
                    .map(|&h| pips_of_hex(view, h))
                    .sum(),
                _ => 0.0,
            },
        ) {
            return a;
        }
        if let Some(a) = best_by(
            legal
                .iter()
                .filter(|a| matches!(a, Action::BuildSettlement(_)))
                .copied(),
            |a| match a {
                Action::BuildSettlement(v) => spot_value(view, v, &prod),
                _ => 0.0,
            },
        ) {
            return a;
        }

        let (goal, cost) = self.goal(view);
        let need = missing(&view.hand, &cost);

        // Development cards.
        let can = |a: Action| legal.contains(&a);
        if can(Action::PlayKnight) && view.players[view.me as usize].knights_played >= 2 {
            return Action::PlayKnight;
        }
        if need.total() >= 1 {
            let wanted: Vec<Resource> = Resource::ALL
                .into_iter()
                .flat_map(|r| std::iter::repeat_n(r, need.get(r) as usize))
                .collect();
            let (a, b) = (wanted[0], *wanted.get(1).unwrap_or(&wanted[0]));
            if can(Action::PlayYearOfPlenty(a.min(b), a.max(b))) {
                return Action::PlayYearOfPlenty(a.min(b), a.max(b));
            }
            if can(Action::PlayMonopoly(a)) {
                return Action::PlayMonopoly(a);
            }
        }
        if goal == Goal::Road && can(Action::PlayRoadBuilding) {
            return Action::PlayRoadBuilding;
        }

        // Roads toward a good spot, when there is nowhere to settle yet.
        if goal != Goal::Settlement {
            if let Some(a) = best_by(
                legal
                    .iter()
                    .filter(|a| matches!(a, Action::BuildRoad(_)))
                    .copied(),
                |a| match a {
                    Action::BuildRoad(e) => road_value(view, e, &prod),
                    _ => 0.0,
                },
            ) {
                if let Action::BuildRoad(e) = a {
                    if road_value(view, e, &prod) > 0.0 {
                        return a;
                    }
                }
            }
        }

        // Trade for what the goal is missing, paying with what it does not need.
        if need.total() > 0 {
            let want = Resource::ALL
                .into_iter()
                .find(|&r| need.get(r) > 0)
                .unwrap();
            let surplus = |r: Resource| view.hand.get(r).saturating_sub(cost.get(r));
            if let Some(give) = Resource::ALL
                .into_iter()
                .find(|&r| r != want && surplus(r) >= view.trade_ratios[r.index()])
            {
                let a = Action::BankTrade { give, get: want };
                if can(a) {
                    return a;
                }
            }
            if self.last_offer_turn != Some(view.turn) {
                if let Some(give) = Resource::ALL
                    .into_iter()
                    .filter(|&r| r != want)
                    .max_by_key(|&r| surplus(r))
                {
                    if surplus(give) > 0 {
                        let a = Action::OfferTrade {
                            give: ResourceSet::single(give, 1),
                            want: ResourceSet::single(want, 1),
                        };
                        if can(a) {
                            self.last_offer_turn = Some(view.turn);
                            return a;
                        }
                    }
                }
            }
        }

        if can(Action::BuyDevCard) && (goal != Goal::City || view.hand.get(Resource::Ore) >= 4) {
            return Action::BuyDevCard;
        }
        Action::EndTurn
    }

    fn robber(&self, view: &PlayerView, legal: &[Action]) -> Action {
        let topo = topology();
        best_by(legal.iter().copied(), |a| {
            let Action::MoveRobber { hex, victim } = a else {
                return f32::MIN;
            };
            let mut score = 0.0;
            for &v in &topo.hex_vertices[hex as usize] {
                if let Some((o, b)) = view.buildings[v as usize] {
                    let mult = if b == Building::City { 2.0 } else { 1.0 };
                    if o == view.me {
                        score -= 100.0;
                    } else {
                        let vp = view.players[o as usize].public_victory_points as f32;
                        score += pips_of_hex(view, hex) * mult * (1.0 + vp / 4.0);
                    }
                }
            }
            if let Some(v) = victim {
                let info = &view.players[v as usize];
                score +=
                    info.public_victory_points as f32 * 0.5 + info.card_count.min(8) as f32 * 0.2;
            }
            score
        })
        .unwrap_or(legal[0])
    }

    fn discard(&self, view: &PlayerView, legal: &[Action]) -> Action {
        let (_, cost) = self.goal(view);
        best_by(legal.iter().copied(), |a| match a {
            Action::Discard(r) => view.hand.get(r) as f32 - cost.get(r) as f32 * 1.5,
            _ => f32::MIN,
        })
        .unwrap_or(legal[0])
    }

    fn respond(&self, view: &PlayerView, legal: &[Action]) -> Action {
        let decline = Action::RespondToTrade { accept: false };
        let accept = Action::RespondToTrade { accept: true };
        let Some(offer) = &view.trade else {
            return decline;
        };
        if !legal.contains(&accept) {
            return decline;
        }
        let offerer_vp = view.players[offer.from as usize].public_victory_points;
        if offerer_vp + 2 >= view.points_to_win {
            return decline;
        }
        let (_, cost) = self.goal(view);
        let need = missing(&view.hand, &cost);
        let helps = Resource::ALL
            .into_iter()
            .any(|r| offer.give.get(r) > 0 && need.get(r) > 0);
        let mut after = view.hand;
        after.sub(&offer.want);
        let hurts = Resource::ALL
            .into_iter()
            .any(|r| after.get(r) < cost.get(r).min(view.hand.get(r)));
        if helps && !hurts && offer.give.total() >= offer.want.total() {
            accept
        } else {
            decline
        }
    }
}

impl Bot for HeuristicBot {
    fn name(&self) -> String {
        "heuristic".into()
    }

    fn act(&mut self, view: &PlayerView, legal: &[Action]) -> Action {
        let prod = production(view, view.me);
        match view.phase {
            Phase::SetupSettlement => best_by(legal.iter().copied(), |a| match a {
                Action::BuildSettlement(v) => spot_value(view, v, &prod),
                _ => f32::MIN,
            })
            .unwrap_or(legal[0]),
            Phase::SetupRoad { .. } | Phase::RoadBuilding { .. } => {
                best_by(legal.iter().copied(), |a| match a {
                    Action::BuildRoad(e) => road_value(view, e, &prod),
                    _ => f32::MIN,
                })
                .unwrap_or(legal[0])
            }
            Phase::BeforeRoll => {
                let topo = topology();
                let blocked = topo.hex_vertices[view.robber as usize]
                    .iter()
                    .any(|&v| matches!(view.buildings[v as usize], Some((o, _)) if o == view.me));
                if blocked && legal.contains(&Action::PlayKnight) {
                    Action::PlayKnight
                } else {
                    Action::RollDice
                }
            }
            Phase::Main => self.main_phase(view, legal),
            Phase::Discard => self.discard(view, legal),
            Phase::MoveRobber => self.robber(view, legal),
            Phase::TradeResponses => self.respond(view, legal),
            Phase::TradeChoosePartner => best_by(legal.iter().copied(), |a| match a {
                Action::ConfirmTrade(p) => {
                    20.0 - view.players[p as usize].public_victory_points as f32
                }
                _ => 0.0,
            })
            .unwrap_or(Action::CancelTrade),
            Phase::GameOver { .. } => legal[0],
        }
    }
}
