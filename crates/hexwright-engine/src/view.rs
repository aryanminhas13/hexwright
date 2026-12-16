//! What one player is allowed to see. Bots receive this, never the full state,
//! so they cannot peek at hidden hands or the deck order.

use std::sync::Arc;

use crate::action::{Building, Event, PlayerId};
use crate::board::Board;
use crate::resources::ResourceSet;
use crate::state::{GameState, Phase, TradeOffer};
use crate::topology::{HexId, NUM_EDGES, NUM_VERTICES};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpponentInfo {
    pub card_count: u32,
    /// Unplayed development cards, including ones bought this turn.
    pub dev_card_count: u32,
    /// Development cards bought this turn (public: everyone sees the purchase).
    pub new_dev_card_count: u32,
    pub played_dev_cards: [u8; 5],
    pub knights_played: u8,
    pub public_victory_points: u8,
    pub longest_road: u8,
}

#[derive(Clone, Debug)]
pub struct PlayerView {
    pub me: PlayerId,
    pub board: Arc<Board>,
    pub points_to_win: u8,
    pub hand: ResourceSet,
    pub dev_cards: [u8; 5],
    pub new_dev_cards: [u8; 5],
    pub trade_ratios: [u8; 5],
    pub players: Vec<OpponentInfo>,
    pub buildings: [Option<(PlayerId, Building)>; NUM_VERTICES],
    pub roads: [Option<PlayerId>; NUM_EDGES],
    pub robber: HexId,
    pub bank: ResourceSet,
    pub dev_deck_size: usize,
    pub current: PlayerId,
    pub phase: Phase,
    pub trade: Option<TradeOffer>,
    pub discard_remaining: u8,
    pub discard_remaining_all: [u8; crate::state::MAX_PLAYERS],
    pub turn: u32,
    pub public: PublicTurnState,
    /// The event log with other players' secrets removed.
    pub events: Vec<Event>,
}

impl GameState {
    pub fn view(&self, me: PlayerId) -> PlayerView {
        let ps = &self.players[me as usize];
        PlayerView {
            me,
            board: Arc::clone(&self.board),
            points_to_win: self.config.points_to_win,
            hand: ps.hand,
            dev_cards: ps.dev_cards,
            new_dev_cards: ps.new_dev_cards,
            trade_ratios: ps.trade_ratios,
            players: (0..self.num_players())
                .map(|p| {
                    let o = &self.players[p as usize];
                    OpponentInfo {
                        card_count: o.hand.total(),
                        dev_card_count: o.dev_card_count(),
                        new_dev_card_count: o.new_dev_cards.iter().map(|&n| n as u32).sum(),
                        played_dev_cards: o.played_dev_cards,
                        knights_played: o.knights_played,
                        public_victory_points: self.public_victory_points(p),
                        longest_road: o.longest_road,
                    }
                })
                .collect(),
            buildings: self.buildings,
            roads: self.roads,
            robber: self.robber,
            bank: self.bank,
            dev_deck_size: self.dev_deck.len(),
            current: self.current,
            phase: self.phase,
            trade: self.trade.clone(),
            discard_remaining: self.discard_remaining[me as usize],
            discard_remaining_all: self.discard_remaining,
            turn: self.turn,
            public: PublicTurnState {
                config: self.config.clone(),
                setup_step: self.setup_step,
                rolled_this_turn: self.rolled_this_turn,
                played_dev_this_turn: self.played_dev_this_turn,
                trade_offers_this_turn: self.trade_offers_this_turn,
                longest_road_holder: self.longest_road_holder,
                largest_army_holder: self.largest_army_holder,
            },
            events: self.events.iter().filter_map(|e| redact(e, me)).collect(),
        }
    }
}

/// Public bookkeeping every player can see, needed to rebuild a full state.
#[derive(Clone, Debug)]
pub struct PublicTurnState {
    pub config: crate::state::Config,
    pub setup_step: u8,
    pub rolled_this_turn: bool,
    pub played_dev_this_turn: bool,
    pub trade_offers_this_turn: u8,
    pub longest_road_holder: Option<PlayerId>,
    pub largest_army_holder: Option<PlayerId>,
}

/// A guess at everything a player cannot see.
#[derive(Clone, Debug)]
pub struct HiddenGuess {
    /// Every player's hand (the viewer's own entry is ignored).
    pub hands: Vec<ResourceSet>,
    /// Every player's playable development cards (viewer's ignored).
    pub dev_cards: Vec<[u8; 5]>,
    /// Every player's development cards bought this turn (viewer's ignored).
    pub new_dev_cards: Vec<[u8; 5]>,
    /// Remaining deck, top card last.
    pub deck: Vec<crate::action::DevCard>,
}

impl PlayerView {
    /// A full game state that agrees with everything this player can see and
    /// uses `guess` for the rest. Search runs on states built this way.
    pub fn to_state(&self, guess: &HiddenGuess, seed: u64) -> GameState {
        let mut config = self.public.config.clone();
        config.record_events = false;
        let mut g =
            GameState::with_board(config, (*self.board).clone(), crate::rng::Rng::new(seed));
        g.buildings = self.buildings;
        g.roads = self.roads;
        g.robber = self.robber;
        g.bank = self.bank;
        g.dev_deck = guess.deck.clone();
        g.current = self.current;
        g.phase = self.phase;
        g.turn = self.turn;
        g.setup_step = self.public.setup_step;
        g.rolled_this_turn = self.public.rolled_this_turn;
        g.played_dev_this_turn = self.public.played_dev_this_turn;
        g.trade_offers_this_turn = self.public.trade_offers_this_turn;
        g.discard_remaining = self.discard_remaining_all;
        g.trade = self.trade.clone();
        g.longest_road_holder = self.public.longest_road_holder;
        g.largest_army_holder = self.public.largest_army_holder;
        for p in 0..g.num_players() {
            let pi = p as usize;
            let info = &self.players[pi];
            let ps = &mut g.players[pi];
            if p == self.me {
                ps.hand = self.hand;
                ps.dev_cards = self.dev_cards;
                ps.new_dev_cards = self.new_dev_cards;
            } else {
                ps.hand = guess.hands[pi];
                ps.dev_cards = guess.dev_cards[pi];
                ps.new_dev_cards = guess.new_dev_cards[pi];
            }
            ps.knights_played = info.knights_played;
            ps.played_dev_cards = info.played_dev_cards;
            ps.longest_road = info.longest_road;
            let mine = |b: &Option<(PlayerId, Building)>, k: Building| *b == Some((p, k));
            ps.settlements_left = 5 - self
                .buildings
                .iter()
                .filter(|b| mine(b, Building::Settlement))
                .count() as u8;
            ps.cities_left = 4 - self
                .buildings
                .iter()
                .filter(|b| mine(b, Building::City))
                .count() as u8;
            ps.roads_left = 15 - self.roads.iter().filter(|r| **r == Some(p)).count() as u8;
        }
        for v in 0..NUM_VERTICES {
            if let Some((o, _)) = self.buildings[v] {
                g.add_harbor(o, v as u8);
            }
        }
        g
    }
}

/// Removes what `me` could not know. Returns None for events hidden entirely.
fn redact(e: &Event, me: PlayerId) -> Option<Event> {
    match e {
        Event::BoughtDevCard { player, .. } if *player != me => Some(Event::BoughtDevCard {
            player: *player,
            card: None,
        }),
        // The thief and the victim see the card; others only see that a steal happened.
        Event::Stole { thief, victim, .. } if *thief != me && *victim != me => Some(Event::Stole {
            thief: *thief,
            victim: *victim,
            resource: None,
        }),
        other => Some(other.clone()),
    }
}
