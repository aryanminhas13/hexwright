//! Plays thousands of random games and checks invariants after every action.

mod common;

use hexwright_engine::action::Building;
use hexwright_engine::resources::BANK_PER_RESOURCE;
use hexwright_engine::topology::{topology, NUM_VERTICES};
use hexwright_engine::{GameState, Phase};

fn check_invariants(g: &GameState) {
    // Every resource card is either in the bank or in a hand.
    for r in 0..5 {
        let held: u32 = g.players.iter().map(|p| p.hand.0[r] as u32).sum();
        assert_eq!(
            held + g.bank.0[r] as u32,
            BANK_PER_RESOURCE as u32,
            "resource {r}"
        );
    }
    // Development cards: deck + held + played knights never exceeds 25.
    let held: u32 = g.players.iter().map(|p| p.dev_card_count()).sum();
    assert!(g.dev_deck.len() as u32 + held <= 25);

    let topo = topology();
    for (i, p) in g.players.iter().enumerate() {
        let settlements = g
            .buildings
            .iter()
            .flatten()
            .filter(|b| **b == (i as u8, Building::Settlement))
            .count();
        let cities = g
            .buildings
            .iter()
            .flatten()
            .filter(|b| **b == (i as u8, Building::City))
            .count();
        let roads = g.roads.iter().filter(|r| **r == Some(i as u8)).count();
        assert_eq!(settlements + p.settlements_left as usize, 5);
        assert_eq!(cities + p.cities_left as usize, 4);
        assert_eq!(roads + p.roads_left as usize, 15);
    }
    // Distance rule: no two buildings on adjacent corners.
    for v in 0..NUM_VERTICES {
        if g.buildings[v].is_some() {
            for &n in &topo.vertex_neighbors[v] {
                assert!(
                    g.buildings[n as usize].is_none(),
                    "adjacent buildings at {v},{n}"
                );
            }
        }
    }
    // A player can reach 10 points on someone else's turn (for example when the
    // longest road moves to them), but wins only on their own turn, so the
    // player whose turn it is never sits at 10+ points in an unfinished game.
    if !g.is_over() && !matches!(g.phase, Phase::SetupSettlement | Phase::SetupRoad { .. }) {
        assert!(
            g.victory_points(g.current) < g.config.points_to_win,
            "current player should have won"
        );
    }
    if let Some(h) = g.longest_road_holder {
        assert!(g.longest_road_length(h) >= 5);
    }
    if let Some(h) = g.largest_army_holder {
        assert!(g.players[h as usize].knights_played >= 3);
    }
    if g.phase == Phase::Discard {
        assert!(g.discard_remaining.iter().any(|&n| n > 0));
    }
}

#[test]
fn random_games_keep_invariants() {
    let games = if cfg!(debug_assertions) { 300 } else { 3000 };
    let mut total_turns = 0u64;
    for seed in 0..games {
        let (g, _) = common::play_random(seed, |g, _| check_invariants(g));
        assert!(g.victory_points(g.winner().unwrap()) >= 10);
        total_turns += g.turn as u64;
    }
    eprintln!("average turns per random game: {}", total_turns / games);
}

#[test]
fn same_seed_same_game() {
    let (a, na) = common::play_random(99, |_, _| {});
    let (b, nb) = common::play_random(99, |_, _| {});
    assert_eq!(na, nb);
    assert_eq!(a.events, b.events);
    assert_eq!(a.winner(), b.winner());
}

#[test]
fn legal_actions_are_exactly_those_that_check() {
    use hexwright_engine::Action;
    // Every listed action passes `check`; a sample of unlisted ones fails it.
    common::play_random(7, |g, _| {
        let legal = g.legal_actions();
        for a in &legal {
            assert!(g.check(a).is_ok());
        }
        for e in 0..72u8 {
            let a = Action::BuildRoad(e);
            if !legal.contains(&a) {
                assert!(g.check(&a).is_err());
            }
        }
    });
}

#[test]
fn views_hide_other_players_secrets() {
    use hexwright_engine::Event;
    common::play_random(11, |g, _| {
        for me in 0..g.num_players() {
            let v = g.view(me);
            for e in &v.events {
                match e {
                    Event::BoughtDevCard { player, card } => {
                        assert_eq!(card.is_some(), *player == me)
                    }
                    Event::Stole {
                        thief,
                        victim,
                        resource,
                    } => {
                        assert_eq!(resource.is_some(), *thief == me || *victim == me)
                    }
                    _ => {}
                }
            }
            assert_eq!(v.hand, g.players[me as usize].hand);
        }
    });
}

#[test]
fn a_view_plus_the_true_hidden_cards_rebuilds_the_game() {
    use hexwright_engine::HiddenGuess;
    common::play_random(21, |g, _| {
        if g.is_over() {
            return;
        }
        let me = g.actor();
        let guess = HiddenGuess {
            hands: g.players.iter().map(|p| p.hand).collect(),
            dev_cards: g.players.iter().map(|p| p.dev_cards).collect(),
            new_dev_cards: g.players.iter().map(|p| p.new_dev_cards).collect(),
            deck: g.dev_deck.clone(),
        };
        let r = g.view(me).to_state(&guess, 0);
        assert_eq!(r.players, g.players);
        assert_eq!(r.phase, g.phase);
        assert_eq!(r.actor(), g.actor());
        assert_eq!(r.legal_actions(), g.legal_actions());
        for p in 0..g.num_players() {
            assert_eq!(r.victory_points(p), g.victory_points(p));
        }
    });
}
