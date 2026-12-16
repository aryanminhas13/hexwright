//! Targeted tests for individual rules, on hand-built positions.

use hexwright_engine::action::Building;
use hexwright_engine::topology::{topology, EdgeId, VertexId};
use hexwright_engine::*;

/// A game past setup with an empty board, player 0 to move in the main phase.
fn blank_main_phase(seed: u64) -> GameState {
    let mut g = GameState::new(Config::default(), seed);
    g.phase = Phase::Main;
    g.bank = ResourceSet([19; 5]);
    g
}

/// A simple path of `len` edges starting at vertex `start`, plus its vertices (depth-first search).
fn path(start: VertexId, len: usize) -> (Vec<EdgeId>, Vec<VertexId>) {
    fn go(verts: &mut Vec<VertexId>, edges: &mut Vec<EdgeId>, len: usize) -> bool {
        if edges.len() == len {
            return true;
        }
        let topo = topology();
        let v = *verts.last().unwrap();
        for &e in &topo.vertex_edges[v as usize] {
            let w = topo.other_end(e, v);
            if verts.contains(&w) {
                continue;
            }
            verts.push(w);
            edges.push(e);
            if go(verts, edges, len) {
                return true;
            }
            verts.pop();
            edges.pop();
        }
        false
    }
    let (mut verts, mut edges) = (vec![start], vec![]);
    assert!(go(&mut verts, &mut edges, len), "no path of length {len}");
    (edges, verts)
}

#[test]
fn setup_runs_in_snake_order_and_second_settlement_pays() {
    let mut g = GameState::new(Config::default(), 1);
    let mut order = vec![];
    while matches!(g.phase, Phase::SetupSettlement | Phase::SetupRoad { .. }) {
        if g.phase == Phase::SetupSettlement {
            order.push(g.current);
        }
        let a = g.legal_actions()[0];
        g.apply(a).unwrap();
    }
    assert_eq!(order, vec![0, 1, 2, 3, 3, 2, 1, 0]);
    assert_eq!(g.phase, Phase::BeforeRoll);
    assert_eq!(g.current, 0);
    let cards: u32 = g.players.iter().map(|p| p.hand.total()).sum();
    assert!(cards > 0, "second settlements produce cards");
}

#[test]
fn settlements_need_distance_and_a_road() {
    let topo = topology();
    let mut g = blank_main_phase(2);
    g.players[0].hand = ResourceSet::new(5, 5, 5, 5, 5);
    let (edges, verts) = path(0, 2);
    g.buildings[verts[0] as usize] = Some((0, Building::Settlement));
    g.players[0].settlements_left = 4;
    // Next to an existing building: too close.
    assert_eq!(
        g.check(&Action::BuildSettlement(verts[1])),
        Err(RuleError::TooCloseToBuilding)
    );
    // Two steps away but no road there yet.
    assert_eq!(
        g.check(&Action::BuildSettlement(verts[2])),
        Err(RuleError::NotConnected)
    );
    g.apply(Action::BuildRoad(edges[0])).unwrap();
    g.apply(Action::BuildRoad(edges[1])).unwrap();
    g.apply(Action::BuildSettlement(verts[2])).unwrap();
    assert_eq!(
        g.buildings[verts[2] as usize],
        Some((0, Building::Settlement))
    );
    assert!(topo.vertex_neighbors[verts[2] as usize].contains(&verts[1]));
}

#[test]
fn longest_road_is_awarded_and_cut_by_an_opponent_settlement() {
    let mut g = blank_main_phase(3);
    let (edges, verts) = path(0, 6);
    g.buildings[verts[0] as usize] = Some((0, Building::Settlement));
    g.players[0].settlements_left = 4;
    g.players[0].hand = ResourceSet::new(10, 10, 0, 0, 0);
    for &e in &edges[..4] {
        g.apply(Action::BuildRoad(e)).unwrap();
    }
    assert_eq!(g.longest_road_holder, None, "4 roads is not enough");
    g.apply(Action::BuildRoad(edges[4])).unwrap();
    assert_eq!(g.longest_road_holder, Some(0));
    assert_eq!(g.victory_points(0), 3);

    // An opponent settlement in the middle cuts the road to 3 and 2: nobody holds it.
    g.buildings[verts[3] as usize] = Some((1, Building::Settlement));
    assert_eq!(g.longest_road_length(0), 3);
}

#[test]
fn a_seven_makes_big_hands_discard_half_then_robber_moves() {
    let mut g = blank_main_phase(4);
    g.phase = Phase::BeforeRoll;
    g.players[1].hand = ResourceSet::new(3, 3, 3, 0, 0); // 9 cards: discards 4
    g.players[2].hand = ResourceSet::new(7, 0, 0, 0, 0); // 7 cards: safe
    g.bank = ResourceSet::new(19 - 10, 19 - 3, 19 - 3, 19, 19);
    g.resolve_roll((3, 4));
    assert_eq!(g.phase, Phase::Discard);
    assert_eq!(g.actor(), 1);
    for r in [
        Resource::Brick,
        Resource::Brick,
        Resource::Brick,
        Resource::Lumber,
    ] {
        g.apply(Action::Discard(r)).unwrap();
    }
    assert_eq!(g.players[1].hand.total(), 5);
    assert_eq!(g.phase, Phase::MoveRobber);
    assert_eq!(g.actor(), 0);
    let stay = Action::MoveRobber {
        hex: g.robber,
        victim: None,
    };
    assert_eq!(g.check(&stay), Err(RuleError::RobberMustMove));
}

#[test]
fn robber_steals_one_card_from_an_adjacent_player() {
    let topo = topology();
    let mut g = blank_main_phase(5);
    g.phase = Phase::MoveRobber;
    let hex = (0..19u8).find(|&h| h != g.robber).unwrap();
    let v = topo.hex_vertices[hex as usize][0];
    g.buildings[v as usize] = Some((2, Building::Settlement));
    g.players[2].hand = ResourceSet::new(0, 0, 0, 0, 1);
    g.bank = ResourceSet::new(19, 19, 19, 19, 18);
    assert_eq!(
        g.check(&Action::MoveRobber { hex, victim: None }),
        Err(RuleError::InvalidVictim),
        "must steal when someone can be robbed"
    );
    g.apply(Action::MoveRobber {
        hex,
        victim: Some(2),
    })
    .unwrap();
    assert_eq!(g.players[0].hand, ResourceSet::new(0, 0, 0, 0, 1));
    assert_eq!(g.players[2].hand.total(), 0);
    assert_eq!(g.robber, hex);
}

#[test]
fn player_trade_offer_accept_and_confirm() {
    let mut g = blank_main_phase(6);
    g.players[0].hand = ResourceSet::new(2, 0, 0, 0, 0);
    g.players[1].hand = ResourceSet::new(0, 0, 0, 0, 1);
    g.players[3].hand = ResourceSet::new(0, 0, 0, 0, 1);
    g.bank = ResourceSet::new(17, 19, 19, 19, 17);
    let give = ResourceSet::new(1, 0, 0, 0, 0);
    let want = ResourceSet::new(0, 0, 0, 0, 1);
    g.apply(Action::OfferTrade { give, want }).unwrap();
    assert_eq!(g.phase, Phase::TradeResponses);
    assert_eq!(g.actor(), 1);
    g.apply(Action::RespondToTrade { accept: true }).unwrap();
    assert_eq!(g.actor(), 2);
    assert_eq!(
        g.check(&Action::RespondToTrade { accept: true }),
        Err(RuleError::CannotAfford),
        "player 2 has no ore"
    );
    g.apply(Action::RespondToTrade { accept: false }).unwrap();
    g.apply(Action::RespondToTrade { accept: true }).unwrap();
    assert_eq!(g.phase, Phase::TradeChoosePartner);
    assert_eq!(
        g.check(&Action::ConfirmTrade(2)),
        Err(RuleError::InvalidTrade)
    );
    g.apply(Action::ConfirmTrade(3)).unwrap();
    assert_eq!(g.players[0].hand, ResourceSet::new(1, 0, 0, 0, 1));
    assert_eq!(g.players[3].hand, ResourceSet::new(1, 0, 0, 0, 0));
    assert_eq!(g.phase, Phase::Main);
}

#[test]
fn harbors_improve_bank_trade_ratios() {
    let mut g = GameState::new(Config::default(), 7);
    let (edge, kind) = g.board.harbors[0];
    let v = topology().edge_vertices[edge as usize][0];
    assert_eq!(g.players[0].trade_ratios, [4; 5]);
    g.apply(Action::BuildSettlement(v)).unwrap();
    let expect = match kind {
        Harbor::Generic => [3; 5],
        Harbor::Special(r) => {
            let mut x = [4; 5];
            x[r.index()] = 2;
            x
        }
    };
    assert_eq!(g.players[0].trade_ratios, expect);

    // Trading at the new ratio.
    let give = Resource::ALL
        .into_iter()
        .min_by_key(|r| expect[r.index()])
        .unwrap();
    let get = Resource::ALL.into_iter().find(|&r| r != give).unwrap();
    g.phase = Phase::Main;
    g.players[0].hand = ResourceSet::single(give, expect[give.index()]);
    g.bank.set(give, 19 - expect[give.index()]);
    g.apply(Action::BankTrade { give, get }).unwrap();
    assert_eq!(g.players[0].hand, ResourceSet::single(get, 1));
}

#[test]
fn dev_cards_cannot_be_played_the_turn_they_are_bought() {
    let mut g = blank_main_phase(8);
    g.dev_deck = vec![DevCard::Knight];
    g.players[0].hand = ResourceSet::new(0, 0, 1, 1, 1);
    g.bank = ResourceSet::new(19, 19, 18, 18, 18);
    g.apply(Action::BuyDevCard).unwrap();
    assert_eq!(
        g.check(&Action::PlayKnight),
        Err(RuleError::DevCardUnavailable)
    );
    g.apply(Action::EndTurn).unwrap();
    assert_eq!(g.players[0].dev_cards[DevCard::Knight.index()], 1);
}

#[test]
fn only_one_dev_card_per_turn() {
    let mut g = blank_main_phase(9);
    g.players[0].dev_cards = [2, 0, 0, 1, 0];
    g.apply(Action::PlayMonopoly(Resource::Ore)).unwrap();
    assert_eq!(
        g.check(&Action::PlayKnight),
        Err(RuleError::AlreadyPlayedDevCard)
    );
}

#[test]
fn bank_shortage_pays_nobody_when_several_are_owed() {
    let topo = topology();
    let mut g = blank_main_phase(10);
    g.phase = Phase::BeforeRoll;
    // Find a producing hex and put two players on it.
    let hex = (0..19u8)
        .find(|&h| g.board.numbers[h as usize] != 0 && h != g.robber)
        .unwrap();
    let n = g.board.numbers[hex as usize];
    let r = g.board.terrain[hex as usize].resource().unwrap();
    let corners = topo.hex_vertices[hex as usize];
    g.buildings[corners[0] as usize] = Some((1, Building::City));
    g.buildings[corners[3] as usize] = Some((2, Building::City));
    // Leave only 1 card of that resource in the bank; the rest sits in player 3's hand.
    g.bank.set(r, 1);
    g.players[3].hand = ResourceSet::single(r, 18);
    let dice = if n <= 6 { (1, n - 1) } else { (6, n - 6) };
    g.resolve_roll(dice);
    assert_eq!(g.players[1].hand.get(r), 0);
    assert_eq!(g.players[2].hand.get(r), 0);
    assert_eq!(g.bank.get(r), 1);
}

#[test]
fn any_dev_card_can_be_played_before_rolling() {
    let mut g = blank_main_phase(11);
    g.phase = Phase::BeforeRoll;
    g.players[0].dev_cards = [0, 0, 1, 0, 0];
    g.apply(Action::PlayYearOfPlenty(Resource::Ore, Resource::Grain))
        .unwrap();
    assert_eq!(g.phase, Phase::BeforeRoll);
    assert_eq!(g.players[0].hand, ResourceSet::new(0, 0, 0, 1, 1));
    g.apply(Action::RollDice).unwrap();
}

#[test]
fn forced_outcomes_replay_recorded_games() {
    let topo = topology();
    let mut g = blank_main_phase(12);
    g.dev_deck = vec![DevCard::Knight, DevCard::Monopoly, DevCard::VictoryPoint];
    g.players[0].hand = ResourceSet::new(0, 0, 1, 1, 1);
    g.bank = ResourceSet::new(19, 19, 18, 18, 18);
    g.force_next_dev_card(DevCard::Monopoly);
    g.apply(Action::BuyDevCard).unwrap();
    assert_eq!(g.players[0].new_dev_cards[DevCard::Monopoly.index()], 1);

    g.phase = Phase::MoveRobber;
    let hex = (0..19u8).find(|&h| h != g.robber).unwrap();
    let v = topo.hex_vertices[hex as usize][0];
    g.buildings[v as usize] = Some((1, Building::Settlement));
    g.players[1].hand = ResourceSet::new(5, 0, 0, 0, 1);
    g.bank = ResourceSet::new(14, 19, 19, 19, 18);
    g.force_next_steal(Resource::Ore);
    g.apply(Action::MoveRobber {
        hex,
        victim: Some(1),
    })
    .unwrap();
    assert_eq!(g.players[1].hand, ResourceSet::new(5, 0, 0, 0, 0));
}
