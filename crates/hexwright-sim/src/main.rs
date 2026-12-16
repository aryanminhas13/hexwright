//! Plays random games as fast as possible and reports throughput.
//!
//! Usage: hexwright-sim [GAMES] [THREADS]

use std::time::Instant;

use hexwright_engine::{Action, Config, GameState, Rng};

fn pick(game: &GameState, rng: &mut Rng) -> Action {
    let legal = game.legal_actions();
    let weight = |a: &Action| -> u32 {
        match a {
            Action::BuildCity(_) => 60,
            Action::BuildSettlement(_) => 40,
            Action::BuildRoad(_) => 6,
            Action::BuyDevCard => 15,
            Action::OfferTrade { .. } => 1,
            Action::BankTrade { .. } => 2,
            _ => 10,
        }
    };
    let total: u32 = legal.iter().map(weight).sum();
    let mut x = rng.below(total);
    for a in &legal {
        if x < weight(a) {
            return *a;
        }
        x -= weight(a);
    }
    unreachable!()
}

fn run(seeds: std::ops::Range<u64>) -> (u64, u64, [u64; 4]) {
    let config = Config {
        record_events: false,
        ..Config::default()
    };
    let (mut actions, mut turns, mut wins) = (0u64, 0u64, [0u64; 4]);
    for seed in seeds {
        let mut g = GameState::new(config.clone(), seed);
        let mut rng = Rng::new(seed.wrapping_mul(31));
        while !g.is_over() {
            let a = pick(&g, &mut rng);
            g.apply(a).expect("legal");
            actions += 1;
        }
        turns += g.turn as u64;
        wins[g.winner().unwrap() as usize] += 1;
    }
    (actions, turns, wins)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let games: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10_000);
    let threads: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(|n| n.get() as u64)
            .unwrap_or(1)
    });

    let start = Instant::now();
    let per = games.div_ceil(threads);
    let handles: Vec<_> = (0..threads)
        .map(|t| {
            let lo = t * per;
            let hi = (lo + per).min(games);
            std::thread::spawn(move || run(lo..hi))
        })
        .collect();
    let (mut actions, mut turns, mut wins) = (0u64, 0u64, [0u64; 4]);
    for h in handles {
        let (a, t, w) = h.join().unwrap();
        actions += a;
        turns += t;
        for i in 0..4 {
            wins[i] += w[i];
        }
    }
    let secs = start.elapsed().as_secs_f64();
    println!("games:            {games}");
    println!("threads:          {threads}");
    println!("time:             {secs:.2}s");
    println!("games per second: {:.0}", games as f64 / secs);
    println!("actions per sec:  {:.0}", actions as f64 / secs);
    println!("avg turns/game:   {:.1}", turns as f64 / games as f64);
    println!("wins by seat:     {wins:?}");
}
