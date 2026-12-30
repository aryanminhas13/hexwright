//! Translates Catanatron's bot protocol into Hexwright views and actions.
//!
//! Catanatron numbers the 54 corners and the harbour slots the same way on every
//! base board, so `layout.json` (made by `tools/catanatron_layout.py`) maps them
//! once onto Hexwright's lattice. Each `decide` message becomes a `PlayerView`,
//! the legal Catanatron actions become Hexwright actions, and the bot's choice
//! is mapped back to the Catanatron action it came from.

use std::collections::HashMap;
use std::sync::Arc;

use hexwright_engine::board::{Board, Harbor, Terrain};
use hexwright_engine::state::MAX_PLAYERS;
use hexwright_engine::topology::{topology, NUM_EDGES, NUM_HEXES, NUM_VERTICES};
use hexwright_engine::view::{OpponentInfo, PublicTurnState};
use hexwright_engine::{
    Action, Building, Config, EdgeId, Event, HexId, Phase, PlayerId, PlayerView, Resource,
    ResourceSet, VertexId,
};
use serde_json::Value;

const LAYOUT: &str = include_str!("../layout.json");
/// Catanatron's resource order.
const CT_RESOURCES: [&str; 5] = ["WOOD", "BRICK", "SHEEP", "WHEAT", "ORE"];
/// Hexwright dev-card order: Knight, RoadBuilding, YearOfPlenty, Monopoly, VictoryPoint.
const CT_DEV: [&str; 5] = [
    "KNIGHT",
    "ROAD_BUILDING",
    "YEAR_OF_PLENTY",
    "MONOPOLY",
    "VICTORY_POINT",
];

pub struct Layout {
    node_to_vertex: Vec<VertexId>,
    tile_to_hex: HashMap<(i64, i64, i64), HexId>,
    port_edge: HashMap<(i64, i64, i64), EdgeId>,
}

fn cube(v: &Value) -> (i64, i64, i64) {
    (
        v[0].as_i64().unwrap(),
        v[1].as_i64().unwrap(),
        v[2].as_i64().unwrap(),
    )
}

impl Layout {
    pub fn load() -> Layout {
        let topo = topology();
        let j: Value = serde_json::from_str(LAYOUT).expect("layout.json");
        let node_to_vertex: Vec<VertexId> = j["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                let pos = (p[0].as_i64().unwrap() as i32, p[1].as_i64().unwrap() as i32);
                topo.vertex_pos
                    .iter()
                    .position(|&q| q == pos)
                    .expect("node on lattice") as VertexId
            })
            .collect();
        let tile_to_hex = j["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                let c = (
                    t["center"][0].as_i64().unwrap() as i32,
                    t["center"][1].as_i64().unwrap() as i32,
                );
                let h = topo
                    .hex_center
                    .iter()
                    .position(|&q| q == c)
                    .expect("tile on lattice");
                (cube(&t["coordinate"]), h as HexId)
            })
            .collect();
        let mut l = Layout {
            node_to_vertex,
            tile_to_hex,
            port_edge: HashMap::new(),
        };
        for p in j["ports"].as_array().unwrap() {
            let a = l.vertex(p["nodes"][0].as_u64().unwrap());
            let b = l.vertex(p["nodes"][1].as_u64().unwrap());
            l.port_edge.insert(cube(&p["coordinate"]), l.edge(a, b));
        }
        l
    }

    fn vertex(&self, node: u64) -> VertexId {
        self.node_to_vertex[node as usize]
    }

    fn edge(&self, a: VertexId, b: VertexId) -> EdgeId {
        topology()
            .edge_vertices
            .iter()
            .position(|&[x, y]| (x == a && y == b) || (x == b && y == a))
            .expect("edge") as EdgeId
    }

    fn edge_of(&self, v: &Value) -> EdgeId {
        self.edge(
            self.vertex(v[0].as_u64().unwrap()),
            self.vertex(v[1].as_u64().unwrap()),
        )
    }

    /// Builds the board from the `map` of a `before` message.
    pub fn board(&self, map: &Value) -> Board {
        let mut terrain = [Terrain::Desert; NUM_HEXES];
        let mut numbers = [0u8; NUM_HEXES];
        let mut harbors = Vec::new();
        for t in map["tiles"].as_array().unwrap() {
            let c = cube(&t["coordinate"]);
            match t["type"].as_str().unwrap() {
                "LAND" => {
                    let h = self.tile_to_hex[&c] as usize;
                    terrain[h] = match t["resource"].as_str() {
                        Some("WOOD") => Terrain::Forest,
                        Some("BRICK") => Terrain::Hills,
                        Some("SHEEP") => Terrain::Pasture,
                        Some("WHEAT") => Terrain::Fields,
                        Some("ORE") => Terrain::Mountains,
                        _ => Terrain::Desert,
                    };
                    numbers[h] = t["number"].as_u64().unwrap_or(0) as u8;
                }
                "PORT" => {
                    let kind = match t["resource"].as_str() {
                        None => Harbor::Generic,
                        Some(r) => Harbor::Special(ct_resource(r)),
                    };
                    harbors.push((self.port_edge[&c], kind));
                }
                _ => {}
            }
        }
        Board::from_parts(terrain, numbers, harbors)
    }
}

pub fn ct_resource(s: &str) -> Resource {
    match s {
        "WOOD" => Resource::Lumber,
        "BRICK" => Resource::Brick,
        "SHEEP" => Resource::Wool,
        "WHEAT" => Resource::Grain,
        _ => Resource::Ore,
    }
}

/// Rebuilds Hexwright's public event log from Catanatron's action history, so
/// the belief tracker sees what a player at the table would: rolls and the
/// production they cause, builds, dev-card buys and plays, discards, robber
/// moves and steals (card unknown), and bank trades.
#[derive(Default)]
pub struct Recorder {
    processed: usize,
    events: Vec<Event>,
    buildings: HashMap<VertexId, (PlayerId, Building)>,
    robber: Option<HexId>,
    bank: [u32; 5],
    settlements: [u8; MAX_PLAYERS],
    free_roads: [u8; MAX_PLAYERS],
}

impl Recorder {
    pub fn events_len(&self) -> usize {
        self.events.len()
    }

    pub fn robber(&self) -> Option<HexId> {
        self.robber
    }

    /// Buildings as this recorder has tracked them.
    pub fn buildings(&self) -> &HashMap<VertexId, (PlayerId, Building)> {
        &self.buildings
    }

    /// The bank as this recorder has tracked it, in Hexwright resource order.
    pub fn bank(&self) -> [u32; 5] {
        self.bank
    }

    pub fn new() -> Recorder {
        Recorder {
            bank: [19; 5],
            ..Recorder::default()
        }
    }

    fn pay(&mut self, cost: ResourceSet) {
        for r in Resource::ALL {
            self.bank[r as usize] += cost.get(r) as u32;
        }
    }

    fn give(&mut self, player: PlayerId, got: ResourceSet) {
        for r in Resource::ALL {
            self.bank[r as usize] -= (got.get(r) as u32).min(self.bank[r as usize]);
        }
        if got.total() > 0 {
            self.events.push(Event::Produced {
                player,
                resources: got,
            });
        }
    }

    fn produce(&mut self, board: &Board, total: u8) {
        let topo = topology();
        let mut payout = [ResourceSet::EMPTY; MAX_PLAYERS];
        let mut totals = [0u32; 5];
        for &h in &board.hexes_by_number[total as usize] {
            if Some(h) == self.robber {
                continue;
            }
            let Some(r) = board.terrain[h as usize].resource() else {
                continue;
            };
            for &v in &topo.hex_vertices[h as usize] {
                if let Some(&(p, b)) = self.buildings.get(&v) {
                    let n = if b == Building::City { 2 } else { 1 };
                    payout[p as usize].add(&ResourceSet::single(r, n));
                    totals[r as usize] += n as u32;
                }
            }
        }
        // Catanatron: a resource the bank cannot pay in full is paid to nobody.
        // Judge that against the bank before anyone is paid.
        let bank = self.bank;
        for (p, mut got) in payout.into_iter().enumerate() {
            for r in Resource::ALL {
                if totals[r as usize] > bank[r as usize] {
                    got.set(r, 0);
                }
            }
            self.give(p as PlayerId, got);
        }
    }

    pub fn update(
        &mut self,
        layout: &Layout,
        board: &Board,
        s: &Value,
        seat: &dyn Fn(&str) -> PlayerId,
    ) -> Vec<Event> {
        use hexwright_engine::resources::{CITY_COST, DEV_CARD_COST, ROAD_COST, SETTLEMENT_COST};
        use hexwright_engine::DevCard;
        let topo = topology();
        if self.robber.is_none() {
            self.robber = Some(board.desert);
        }
        let records = s["action_records"].as_array().unwrap();
        for rec in &records[self.processed.min(records.len())..] {
            let a = &rec[0];
            let p = seat(a[0].as_str().unwrap());
            let pi = p as usize;
            let v = &a[2];
            match a[1].as_str().unwrap() {
                "ROLL" => {
                    let d = &rec[1];
                    let (x, y) = (
                        d[0].as_u64().unwrap_or(0) as u8,
                        d[1].as_u64().unwrap_or(0) as u8,
                    );
                    self.events.push(Event::Rolled {
                        player: p,
                        dice: (x, y),
                    });
                    if x + y != 7 {
                        self.produce(board, x + y);
                    }
                }
                "BUILD_SETTLEMENT" => {
                    let vx = layout.vertex(v.as_u64().unwrap());
                    self.buildings.insert(vx, (p, Building::Settlement));
                    self.settlements[pi] += 1;
                    self.events.push(Event::Built {
                        player: p,
                        building: Building::Settlement,
                        vertex: vx,
                    });
                    match self.settlements[pi] {
                        1 => {}
                        2 => {
                            // Second opening settlement pays one card per neighbouring tile.
                            let mut got = ResourceSet::EMPTY;
                            for &h in &topo.vertex_hexes[vx as usize] {
                                if let Some(r) = board.terrain[h as usize].resource() {
                                    got.add(&ResourceSet::single(r, 1));
                                }
                            }
                            self.give(p, got);
                        }
                        _ => self.pay(SETTLEMENT_COST),
                    }
                }
                "BUILD_CITY" => {
                    let vx = layout.vertex(v.as_u64().unwrap());
                    self.buildings.insert(vx, (p, Building::City));
                    self.pay(CITY_COST);
                    self.events.push(Event::Built {
                        player: p,
                        building: Building::City,
                        vertex: vx,
                    });
                }
                "BUILD_ROAD" => {
                    let roads_so_far = self
                        .events
                        .iter()
                        .filter(|e| matches!(e, Event::BuiltRoad { player, .. } if *player == p))
                        .count();
                    if roads_so_far < 2 {
                        // Opening roads are free.
                    } else if self.free_roads[pi] > 0 {
                        self.free_roads[pi] -= 1;
                    } else {
                        self.pay(ROAD_COST);
                    }
                    self.events.push(Event::BuiltRoad {
                        player: p,
                        edge: layout.edge_of(v),
                    });
                }
                "BUY_DEVELOPMENT_CARD" => {
                    self.pay(DEV_CARD_COST);
                    self.events.push(Event::BoughtDevCard {
                        player: p,
                        card: None,
                    });
                }
                "PLAY_KNIGHT_CARD" => self.events.push(Event::PlayedDevCard {
                    player: p,
                    card: DevCard::Knight,
                }),
                "PLAY_ROAD_BUILDING" => {
                    self.free_roads[pi] = 2;
                    self.events.push(Event::PlayedDevCard {
                        player: p,
                        card: DevCard::RoadBuilding,
                    });
                }
                "PLAY_YEAR_OF_PLENTY" => {
                    let mut got = ResourceSet::EMPTY;
                    for r in v
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|x| x.as_str())
                    {
                        got.add(&ResourceSet::single(ct_resource(r), 1));
                    }
                    for r in Resource::ALL {
                        self.bank[r as usize] -= (got.get(r) as u32).min(self.bank[r as usize]);
                    }
                    self.events.push(Event::PlayedDevCard {
                        player: p,
                        card: DevCard::YearOfPlenty,
                    });
                    self.events.push(Event::YearOfPlenty {
                        player: p,
                        resources: got,
                    });
                }
                "PLAY_MONOPOLY" => {
                    // The record does not say how many cards were taken, but the bank does.
                    let r = ct_resource(v.as_str().unwrap_or("ORE"));
                    self.events.push(Event::PlayedDevCard {
                        player: p,
                        card: DevCard::Monopoly,
                    });
                    self.events.push(Event::Monopoly {
                        player: p,
                        resource: r,
                        taken: 0,
                    });
                    // Every copy outside the bank is now in the monopolist's hand.
                    let count = 19u32.saturating_sub(self.bank[r as usize]) as u8;
                    self.events.push(Event::ResourceCountKnown {
                        player: p,
                        resource: r,
                        count,
                    });
                }
                "DISCARD_RESOURCE" => {
                    if let Some(r) = v.as_str().or(rec[1].as_str()) {
                        let r = ct_resource(r);
                        self.bank[r as usize] += 1;
                        self.events.push(Event::Discarded {
                            player: p,
                            resource: r,
                        });
                    }
                }
                "MOVE_ROBBER" => {
                    if let Some(&h) = layout.tile_to_hex.get(&cube(&v[0])) {
                        self.robber = Some(h);
                        self.events.push(Event::RobberMoved { player: p, hex: h });
                    }
                    if let Some(victim) = v[1].as_str() {
                        self.events.push(Event::Stole {
                            thief: p,
                            victim: seat(victim),
                            resource: None,
                        });
                    }
                }
                "MARITIME_TRADE" => {
                    let arr = v.as_array().unwrap();
                    let mut gave = ResourceSet::EMPTY;
                    for x in &arr[..4] {
                        if let Some(r) = x.as_str() {
                            gave.add(&ResourceSet::single(ct_resource(r), 1));
                        }
                    }
                    let got = ct_resource(arr[4].as_str().unwrap());
                    self.pay(gave);
                    self.bank[got as usize] = self.bank[got as usize].saturating_sub(1);
                    self.events.push(Event::BankTraded {
                        player: p,
                        gave,
                        got,
                    });
                }
                "END_TURN" => self.events.push(Event::TurnEnded { player: p }),
                _ => {}
            }
        }
        self.processed = records.len();
        self.events.clone()
    }
}

/// One decision: the view, and Hexwright actions paired with the Catanatron
/// action each stands for.
pub struct Decision {
    pub view: PlayerView,
    pub options: Vec<(Action, Value)>,
}

pub fn decision(
    layout: &Layout,
    board: &Arc<Board>,
    recorder: &mut Recorder,
    msg: &Value,
) -> Decision {
    let s = &msg["state"];
    let colors: Vec<&str> = s["colors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    let seat = |c: &str| colors.iter().position(|&x| x == c).unwrap() as PlayerId;
    let me = seat(msg["color"].as_str().unwrap());
    let n = colors.len();
    let ps = &s["player_state"];
    let key = |p: usize, k: &str| ps[format!("P{p}_{k}")].clone();
    let num = |p: usize, k: &str| key(p, k).as_u64().unwrap_or(0) as u32;
    let flag = |p: usize, k: &str| key(p, k).as_bool().unwrap_or(false);

    let mut buildings = [None; NUM_VERTICES];
    let mut roads = [None; NUM_EDGES];
    for b in s["board"]["buildings"].as_array().unwrap() {
        let v = layout.vertex(b[0].as_u64().unwrap());
        let kind = if b[2] == "CITY" {
            Building::City
        } else {
            Building::Settlement
        };
        buildings[v as usize] = Some((seat(b[1].as_str().unwrap()), kind));
    }
    for (c, owned) in s["buildings_by_color"].as_object().unwrap() {
        if let Some(rs) = owned.get("ROAD").and_then(|r| r.as_array()) {
            for r in rs {
                roads[layout.edge_of(r) as usize] = Some(seat(c));
            }
        }
    }

    let mut hand = ResourceSet::EMPTY;
    for r in CT_RESOURCES {
        hand.add(&ResourceSet::single(
            ct_resource(r),
            num(me as usize, &format!("{r}_IN_HAND")) as u8,
        ));
    }
    let mut dev_cards = [0u8; 5];
    let mut new_dev_cards = [0u8; 5];
    for (i, d) in CT_DEV.iter().enumerate() {
        let count = num(me as usize, &format!("{d}_IN_HAND")) as u8;
        // Catanatron only says whether a card of this kind was held at the start of the turn.
        if *d == "VICTORY_POINT" || flag(me as usize, &format!("{d}_OWNED_AT_START")) {
            dev_cards[i] = count;
        } else {
            new_dev_cards[i] = count;
        }
    }
    let mut players = Vec::new();
    for p in 0..n {
        let mut played = [0u8; 5];
        for (i, d) in CT_DEV.iter().enumerate() {
            played[i] = num(p, &format!("PLAYED_{d}")) as u8;
        }
        let (cards, devs) = if p == me as usize {
            (
                hand.total(),
                dev_cards
                    .iter()
                    .chain(&new_dev_cards)
                    .map(|&x| x as u32)
                    .sum(),
            )
        } else {
            (
                num(p, "NUM_RESOURCES_IN_HAND"),
                num(p, "NUM_DEVELOPMENT_CARDS_IN_HAND"),
            )
        };
        players.push(OpponentInfo {
            card_count: cards,
            dev_card_count: devs,
            new_dev_card_count: 0,
            played_dev_cards: played,
            knights_played: played[0],
            public_victory_points: num(p, "VICTORY_POINTS") as u8,
            longest_road: num(p, "LONGEST_ROAD_LENGTH") as u8,
        });
    }
    let bank_ct: Vec<u8> = s["resource_freqdeck"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_u64().unwrap() as u8)
        .collect();
    let mut bank = ResourceSet::EMPTY;
    for (i, r) in CT_RESOURCES.iter().enumerate() {
        bank.add(&ResourceSet::single(ct_resource(r), bank_ct[i]));
    }
    let dev_deck_size: usize = s["development_listdeck"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v.as_u64().unwrap() as usize)
        .sum();
    let robber = layout.tile_to_hex[&cube(&s["board"]["robber_coordinate"])];
    let current = s["current_turn_index"].as_u64().unwrap_or(0) as PlayerId;
    let rolled = flag(current as usize, "HAS_ROLLED");
    let setup_roads = roads.iter().filter(|r| r.is_some()).count();
    let prompt = s["current_prompt"].as_str().unwrap_or("");
    let mut discard_all = [0u8; MAX_PLAYERS];
    let phase = match prompt {
        "BUILD_INITIAL_SETTLEMENT" => Phase::SetupSettlement,
        "BUILD_INITIAL_ROAD" => {
            // The settlement still without a road of mine next to it.
            let topo = topology();
            let v = (0..NUM_VERTICES)
                .filter(|&v| buildings[v] == Some((me, Building::Settlement)))
                .find(|&v| {
                    topo.vertex_edges[v]
                        .iter()
                        .all(|&e| roads[e as usize] != Some(me))
                })
                .unwrap_or(0);
            Phase::SetupRoad {
                settlement: v as VertexId,
            }
        }
        "DISCARD" => {
            for (i, c) in s["discard_counts"].as_array().unwrap().iter().enumerate() {
                discard_all[i] = c.as_u64().unwrap_or(0) as u8;
            }
            Phase::Discard
        }
        "MOVE_ROBBER" => Phase::MoveRobber,
        _ if s["is_road_building"].as_bool().unwrap_or(false) => Phase::RoadBuilding {
            roads_left: s["free_roads_available"].as_u64().unwrap_or(0) as u8,
        },
        _ if rolled => Phase::Main,
        _ => Phase::BeforeRoll,
    };
    let in_setup = s["is_initial_build_phase"].as_bool().unwrap_or(false);
    let holder = |k: &str| (0..n).find(|&p| flag(p, k)).map(|p| p as PlayerId);

    let events = recorder.update(layout, board, s, &seat);

    let mut trade_ratios = [4u8; 5];
    for (b, h) in buildings.iter().zip(board.vertex_harbor.iter()) {
        if matches!(b, Some((o, _)) if *o == me) {
            match h {
                Some(Harbor::Generic) => trade_ratios.iter_mut().for_each(|x| *x = (*x).min(3)),
                Some(Harbor::Special(r)) => trade_ratios[*r as usize] = 2,
                None => {}
            }
        }
    }
    let config = Config {
        num_players: n as u8,
        points_to_win: s["game"]["vps_to_win"].as_u64().unwrap_or(10) as u8,
        discard_limit: s["game"]["discard_limit"].as_u64().unwrap_or(7) as u8,
        max_trade_offers_per_turn: 0,
        record_events: false,
    };
    let view = PlayerView {
        me,
        board: Arc::clone(board),
        points_to_win: config.points_to_win,
        hand,
        dev_cards,
        new_dev_cards,
        trade_ratios,
        players,
        buildings,
        roads,
        robber,
        bank,
        dev_deck_size,
        current: if in_setup { me } else { current },
        phase,
        trade: None,
        discard_remaining: discard_all[me as usize],
        discard_remaining_all: discard_all,
        turn: s["num_turns"].as_u64().unwrap_or(0) as u32,
        public: PublicTurnState {
            config,
            setup_step: if in_setup {
                setup_roads as u8
            } else {
                2 * n as u8
            },
            rolled_this_turn: rolled,
            played_dev_this_turn: flag(current as usize, "HAS_PLAYED_DEVELOPMENT_CARD_IN_TURN"),
            trade_offers_this_turn: 0,
            longest_road_holder: holder("HAS_ROAD"),
            largest_army_holder: holder("HAS_ARMY"),
        },
        events,
    };

    let mut options = Vec::new();
    for a in msg["playable_actions"].as_array().unwrap() {
        if let Some(h) = to_hexwright(layout, a, &seat) {
            options.push((h, a.clone()));
        }
    }
    Decision { view, options }
}

fn to_hexwright(layout: &Layout, a: &Value, seat: &dyn Fn(&str) -> PlayerId) -> Option<Action> {
    let v = &a[2];
    Some(match a[1].as_str()? {
        "ROLL" => Action::RollDice,
        "END_TURN" => Action::EndTurn,
        "BUILD_SETTLEMENT" => Action::BuildSettlement(layout.vertex(v.as_u64()?)),
        "BUILD_CITY" => Action::BuildCity(layout.vertex(v.as_u64()?)),
        "BUILD_ROAD" => Action::BuildRoad(layout.edge_of(v)),
        "BUY_DEVELOPMENT_CARD" => Action::BuyDevCard,
        "PLAY_KNIGHT_CARD" => Action::PlayKnight,
        "PLAY_ROAD_BUILDING" => Action::PlayRoadBuilding,
        "PLAY_MONOPOLY" => Action::PlayMonopoly(ct_resource(v.as_str()?)),
        "PLAY_YEAR_OF_PLENTY" => {
            let a = ct_resource(v[0].as_str()?);
            let b = v
                .get(1)
                .and_then(|x| x.as_str())
                .map(ct_resource)
                .unwrap_or(a);
            Action::PlayYearOfPlenty(a, b)
        }
        "DISCARD_RESOURCE" => Action::Discard(ct_resource(v.as_str()?)),
        "MOVE_ROBBER" => Action::MoveRobber {
            hex: *layout.tile_to_hex.get(&cube(&v[0]))?,
            victim: v[1].as_str().map(seat),
        },
        "MARITIME_TRADE" => {
            let arr = v.as_array()?;
            Action::BankTrade {
                give: ct_resource(arr[0].as_str()?),
                get: ct_resource(arr[4].as_str()?),
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_a_bijection_onto_the_board() {
        let l = Layout::load();
        let mut seen = l.node_to_vertex.clone();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), NUM_VERTICES);
        assert_eq!(l.tile_to_hex.len(), NUM_HEXES);
        assert_eq!(l.port_edge.len(), 9);
        let coast = &topology().coastal_edges;
        assert!(l.port_edge.values().all(|e| coast.contains(e)));
    }
}
