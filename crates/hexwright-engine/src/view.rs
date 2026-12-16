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
    pub dev_card_count: u32,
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
    pub turn: u32,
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
            turn: self.turn,
            events: self.events.iter().filter_map(|e| redact(e, me)).collect(),
        }
    }
}

/// Removes what `me` could not know. Returns None for events hidden entirely.
fn redact(e: &Event, me: PlayerId) -> Option<Event> {
    match e {
        Event::BoughtDevCard { player, .. } if *player != me => None,
        // The thief and the victim see the card; others only see that a steal happened.
        Event::Stole { thief, victim, .. } if *thief != me && *victim != me => None,
        other => Some(other.clone()),
    }
}
