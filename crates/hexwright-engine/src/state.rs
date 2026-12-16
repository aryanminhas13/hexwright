//! The full game state. It holds hidden information (hands, the deck order), so
//! bots must receive a `PlayerView` instead of this struct.

use std::sync::Arc;

use crate::action::{Building, DevCard, Event, PlayerId};
use crate::board::{Board, Harbor};
use crate::resources::{ResourceSet, BANK_PER_RESOURCE};
use crate::rng::Rng;
use crate::topology::{topology, EdgeId, HexId, VertexId, NUM_EDGES, NUM_VERTICES};

pub const MAX_PLAYERS: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub num_players: u8,
    pub points_to_win: u8,
    /// Players holding more than this many cards discard half on a 7.
    pub discard_limit: u8,
    /// Caps player-to-player offers per turn so games always finish.
    pub max_trade_offers_per_turn: u8,
    /// Record an event log (turn off for raw simulation speed).
    pub record_events: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            num_players: 4,
            points_to_win: 10,
            discard_limit: 7,
            max_trade_offers_per_turn: 3,
            record_events: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerState {
    pub hand: ResourceSet,
    /// Development cards that can be played (bought on an earlier turn).
    pub dev_cards: [u8; 5],
    /// Development cards bought this turn; they cannot be played until next turn.
    pub new_dev_cards: [u8; 5],
    pub knights_played: u8,
    /// Development cards played so far, by kind (public).
    pub played_dev_cards: [u8; 5],
    pub roads_left: u8,
    pub settlements_left: u8,
    pub cities_left: u8,
    /// Bank trade ratio per resource (4, 3 or 2).
    pub trade_ratios: [u8; 5],
    pub longest_road: u8,
}

impl PlayerState {
    fn new() -> Self {
        PlayerState {
            hand: ResourceSet::EMPTY,
            dev_cards: [0; 5],
            new_dev_cards: [0; 5],
            knights_played: 0,
            played_dev_cards: [0; 5],
            roads_left: 15,
            settlements_left: 5,
            cities_left: 4,
            trade_ratios: [4; 5],
            longest_road: 0,
        }
    }

    pub fn dev_card_count(&self) -> u32 {
        self.dev_cards
            .iter()
            .chain(self.new_dev_cards.iter())
            .map(|&n| n as u32)
            .sum()
    }

    pub fn hidden_victory_points(&self) -> u8 {
        let i = DevCard::VictoryPoint.index();
        self.dev_cards[i] + self.new_dev_cards[i]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Opening placements, in snake order.
    SetupSettlement,
    SetupRoad {
        settlement: VertexId,
    },
    /// Start of a turn: roll, or play a knight first.
    BeforeRoll,
    Main,
    /// After a 7, players over the limit discard one card at a time.
    Discard,
    MoveRobber,
    RoadBuilding {
        roads_left: u8,
    },
    /// Other players answer the open offer one at a time, in turn order.
    TradeResponses,
    /// The offering player picks a partner among those who accepted, or cancels.
    TradeChoosePartner,
    GameOver {
        winner: PlayerId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeOffer {
    pub from: PlayerId,
    pub give: ResourceSet,
    pub want: ResourceSet,
    pub responses: [Option<bool>; MAX_PLAYERS],
}

#[derive(Clone, Debug)]
pub struct GameState {
    pub config: Config,
    pub board: Arc<Board>,
    pub players: Vec<PlayerState>,
    /// Building on each vertex: `(owner, kind)`.
    pub buildings: [Option<(PlayerId, Building)>; NUM_VERTICES],
    pub roads: [Option<PlayerId>; NUM_EDGES],
    pub robber: HexId,
    pub bank: ResourceSet,
    pub dev_deck: Vec<DevCard>,
    pub current: PlayerId,
    pub phase: Phase,
    /// Completed turns since setup ended.
    pub turn: u32,
    pub(crate) setup_step: u8,
    pub(crate) rolled_this_turn: bool,
    pub(crate) played_dev_this_turn: bool,
    pub(crate) trade_offers_this_turn: u8,
    pub discard_remaining: [u8; MAX_PLAYERS],
    pub trade: Option<TradeOffer>,
    pub longest_road_holder: Option<PlayerId>,
    pub largest_army_holder: Option<PlayerId>,
    pub last_roll: Option<(u8, u8)>,
    pub events: Vec<Event>,
    pub(crate) rng: Rng,
    pub(crate) forced_dev_card: Option<DevCard>,
    pub(crate) forced_steal: Option<crate::resources::Resource>,
}

impl GameState {
    /// A new game on a random board generated from `seed`.
    pub fn new(config: Config, seed: u64) -> GameState {
        let mut rng = Rng::new(seed);
        let board = Board::random(&mut rng);
        GameState::with_board(config, board, rng)
    }

    pub fn with_board(config: Config, board: Board, mut rng: Rng) -> GameState {
        assert!((2..=MAX_PLAYERS as u8).contains(&config.num_players));
        let mut dev_deck: Vec<DevCard> = DevCard::DECK
            .iter()
            .flat_map(|&(c, n)| std::iter::repeat_n(c, n as usize))
            .collect();
        rng.shuffle(&mut dev_deck);
        let robber = board.desert;
        GameState {
            players: (0..config.num_players)
                .map(|_| PlayerState::new())
                .collect(),
            config,
            board: Arc::new(board),
            buildings: [None; NUM_VERTICES],
            roads: [None; NUM_EDGES],
            robber,
            bank: ResourceSet([BANK_PER_RESOURCE; 5]),
            dev_deck,
            current: 0,
            phase: Phase::SetupSettlement,
            turn: 0,
            setup_step: 0,
            rolled_this_turn: false,
            played_dev_this_turn: false,
            trade_offers_this_turn: 0,
            discard_remaining: [0; MAX_PLAYERS],
            trade: None,
            longest_road_holder: None,
            largest_army_holder: None,
            last_roll: None,
            events: Vec::new(),
            rng,
            forced_dev_card: None,
            forced_steal: None,
        }
    }

    /// Replaces the random number generator (search uses a fresh seed per
    /// simulation so that dice and draws differ between simulations).
    pub fn reseed(&mut self, seed: u64) {
        self.rng = Rng::new(seed);
    }

    pub fn num_players(&self) -> u8 {
        self.config.num_players
    }

    pub fn is_over(&self) -> bool {
        matches!(self.phase, Phase::GameOver { .. })
    }

    pub fn winner(&self) -> Option<PlayerId> {
        match self.phase {
            Phase::GameOver { winner } => Some(winner),
            _ => None,
        }
    }

    /// The player who must act next. Usually the current player, but during
    /// discards and trade responses it is someone else.
    pub fn actor(&self) -> PlayerId {
        match self.phase {
            Phase::Discard => (0..self.num_players())
                .map(|i| (self.current + i) % self.num_players())
                .find(|&p| self.discard_remaining[p as usize] > 0)
                .unwrap_or(self.current),
            Phase::TradeResponses => {
                let offer = self.trade.as_ref().expect("open offer");
                (1..self.num_players())
                    .map(|i| (offer.from + i) % self.num_players())
                    .find(|&p| offer.responses[p as usize].is_none())
                    .unwrap_or(self.current)
            }
            _ => self.current,
        }
    }

    /// Points visible to everyone (excludes unrevealed victory point cards).
    pub fn public_victory_points(&self, p: PlayerId) -> u8 {
        let mut vp = 0;
        for b in self.buildings.iter().flatten() {
            if b.0 == p {
                vp += match b.1 {
                    Building::Settlement => 1,
                    Building::City => 2,
                };
            }
        }
        if self.longest_road_holder == Some(p) {
            vp += 2;
        }
        if self.largest_army_holder == Some(p) {
            vp += 2;
        }
        vp
    }

    /// Whether the current player has rolled this turn.
    pub fn has_rolled(&self) -> bool {
        self.rolled_this_turn
    }

    pub fn victory_points(&self, p: PlayerId) -> u8 {
        self.public_victory_points(p) + self.players[p as usize].hidden_victory_points()
    }

    pub(crate) fn emit(&mut self, e: Event) {
        if self.config.record_events {
            self.events.push(e);
        }
    }

    pub(crate) fn add_harbor(&mut self, p: PlayerId, v: VertexId) {
        if let Some(h) = self.board.vertex_harbor[v as usize] {
            let ratios = &mut self.players[p as usize].trade_ratios;
            match h {
                Harbor::Generic => ratios.iter_mut().for_each(|r| *r = (*r).min(3)),
                Harbor::Special(res) => ratios[res.index()] = 2,
            }
        }
    }

    /// Length of `p`'s longest continuous road. Opponent buildings break a road.
    pub fn longest_road_length(&self, p: PlayerId) -> u8 {
        let topo = topology();
        let owned: Vec<EdgeId> = (0..NUM_EDGES as EdgeId)
            .filter(|&e| self.roads[e as usize] == Some(p))
            .collect();
        if owned.is_empty() {
            return 0;
        }
        let blocked = |v: VertexId| matches!(self.buildings[v as usize], Some((o, _)) if o != p);
        fn dfs(
            s: &GameState,
            p: PlayerId,
            v: VertexId,
            used: u128,
            blocked: &dyn Fn(VertexId) -> bool,
        ) -> u8 {
            let topo = topology();
            let mut best = 0;
            for &e in &topo.vertex_edges[v as usize] {
                if s.roads[e as usize] == Some(p) && used & (1u128 << e) == 0 {
                    let w = topo.other_end(e, v);
                    let further = if blocked(w) {
                        0
                    } else {
                        dfs(s, p, w, used | (1u128 << e), blocked)
                    };
                    best = best.max(1 + further);
                }
            }
            best
        }
        let mut best = 0;
        for &e in &owned {
            for v in topo.edge_vertices[e as usize] {
                best = best.max(dfs(self, p, v, 0, &blocked));
            }
        }
        best
    }

    /// Players other than `thief` with a building on `hex` and at least one card.
    pub fn robbable_players(&self, hex: HexId, thief: PlayerId) -> Vec<PlayerId> {
        let mut out = Vec::new();
        for &v in &topology().hex_vertices[hex as usize] {
            if let Some((o, _)) = self.buildings[v as usize] {
                if o != thief && self.players[o as usize].hand.total() > 0 && !out.contains(&o) {
                    out.push(o);
                }
            }
        }
        out
    }
}
