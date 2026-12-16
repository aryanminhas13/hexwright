use hexwright_engine::{Action, GameState, Rng};

/// A random player that prefers building over ending the turn, so random games finish.
pub fn pick(game: &GameState, rng: &mut Rng) -> Action {
    let legal = game.legal_actions();
    assert!(
        !legal.is_empty(),
        "no legal actions in phase {:?}",
        game.phase
    );
    let weight = |a: &Action| -> u32 {
        match a {
            Action::BuildCity(_) => 60,
            Action::BuildSettlement(_) => 40,
            Action::BuildRoad(_) => 6,
            Action::BuyDevCard => 15,
            Action::PlayKnight
            | Action::PlayRoadBuilding
            | Action::PlayYearOfPlenty(..)
            | Action::PlayMonopoly(_) => 3,
            Action::OfferTrade { .. } => 1,
            Action::BankTrade { .. } => 2,
            _ => 10,
        }
    };
    let total: u32 = legal.iter().map(weight).sum();
    let mut x = rng.below(total);
    for a in &legal {
        let w = weight(a);
        if x < w {
            return *a;
        }
        x -= w;
    }
    unreachable!()
}

/// Plays a full random game, calling `each` after every action. Returns the action count.
pub fn play_random(seed: u64, mut each: impl FnMut(&GameState, &Action)) -> (GameState, usize) {
    let mut game = GameState::new(Default::default(), seed);
    let mut rng = Rng::new(seed ^ 0xDEAD_BEEF);
    let mut n = 0;
    while !game.is_over() {
        let a = pick(&game, &mut rng);
        game.apply(a)
            .unwrap_or_else(|e| panic!("legal action {a:?} rejected: {e}"));
        each(&game, &a);
        n += 1;
        assert!(n < 50_000, "game {seed} did not finish");
    }
    (game, n)
}
