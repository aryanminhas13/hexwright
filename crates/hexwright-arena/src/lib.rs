//! Tournament harness.
//!
//! Luck matters a lot in this game, so results from a few dozen games say
//! little. The harness cuts the noise in two ways borrowed from duplicate
//! poker and bridge: every lineup plays the same seeded boards and dice, and
//! each board is played once per seat rotation, so every bot sits in every
//! seat on every board. Win rates come with Wilson 95% confidence intervals.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use hexwright_bots::{by_name, Bot};
use hexwright_engine::{Config, GameState, PlayerId};

#[derive(Clone, Debug)]
pub struct TournamentConfig {
    /// Bot names, one per seat in the base rotation.
    pub lineup: Vec<String>,
    /// Number of boards; each is played once per seat rotation.
    pub boards: u64,
    pub first_seed: u64,
    pub threads: usize,
    /// Games longer than this many turns count as unfinished (no winner).
    pub max_turns: u32,
}

#[derive(Clone, Debug, Default)]
pub struct BotStats {
    pub name: String,
    pub games: u64,
    pub wins: u64,
    pub total_vp: u64,
}

impl BotStats {
    pub fn win_rate(&self) -> f64 {
        if self.games == 0 {
            0.0
        } else {
            self.wins as f64 / self.games as f64
        }
    }

    pub fn avg_vp(&self) -> f64 {
        self.total_vp as f64 / self.games.max(1) as f64
    }

    /// Wilson score 95% interval for the win rate.
    pub fn wilson(&self) -> (f64, f64) {
        wilson(self.wins, self.games)
    }
}

pub fn wilson(wins: u64, n: u64) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let z = 1.96f64;
    let n = n as f64;
    let p = wins as f64 / n;
    let denom = 1.0 + z * z / n;
    let centre = (p + z * z / (2.0 * n)) / denom;
    let half = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt() / denom;
    ((centre - half).max(0.0), (centre + half).min(1.0))
}

#[derive(Debug)]
pub struct GameResult {
    pub seed: u64,
    /// Bot index (into the lineup) sitting in each seat.
    pub seating: Vec<usize>,
    pub winner_seat: Option<PlayerId>,
    pub vp: Vec<u8>,
    pub turns: u32,
}

#[derive(Debug)]
pub struct TournamentResult {
    /// One entry per lineup position (a bot name can appear more than once).
    pub per_slot: Vec<BotStats>,
    pub games: Vec<GameResult>,
    pub unfinished: u64,
    pub avg_turns: f64,
}

/// Plays one game; `bots[seat]` controls that seat.
pub fn play_game(seed: u64, bots: &mut [Box<dyn Bot>], max_turns: u32) -> (GameState, bool) {
    let config = Config {
        num_players: bots.len() as u8,
        // Bots that track hands read the event log from their views.
        record_events: true,
        ..Config::default()
    };
    let mut game = GameState::new(config, seed);
    while !game.is_over() && game.turn < max_turns {
        let p = game.actor();
        let legal = game.legal_actions();
        let view = game.view(p);
        let action = bots[p as usize].act(&view, &legal);
        if game.apply(action).is_err() {
            // A bot returned an illegal action: play the first legal one instead.
            game.apply(legal[0]).expect("first legal action");
        }
    }
    let finished = game.is_over();
    (game, finished)
}

pub fn run(cfg: &TournamentConfig) -> TournamentResult {
    let n = cfg.lineup.len();
    for name in &cfg.lineup {
        assert!(by_name(name, 0).is_some(), "unknown bot {name}");
    }
    let jobs: Vec<(u64, usize)> = (0..cfg.boards)
        .flat_map(|b| (0..n).map(move |rot| (cfg.first_seed + b, rot)))
        .collect();
    let jobs = Arc::new(jobs);
    let next = Arc::new(AtomicU64::new(0));
    let results = Arc::new(Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..cfg.threads.max(1) {
            let (jobs, next, results) = (jobs.clone(), next.clone(), results.clone());
            s.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed) as usize;
                if i >= jobs.len() {
                    break;
                }
                let (seed, rot) = jobs[i];
                // Seat s is played by lineup entry (s + rot) % n.
                let seating: Vec<usize> = (0..n).map(|s| (s + rot) % n).collect();
                let mut bots: Vec<Box<dyn Bot>> = seating
                    .iter()
                    .map(|&k| by_name(&cfg.lineup[k], seed * 31 + k as u64).unwrap())
                    .collect();
                let (g, finished) = play_game(seed, &mut bots, cfg.max_turns);
                let r = GameResult {
                    seed,
                    winner_seat: if finished { g.winner() } else { None },
                    vp: (0..n as u8).map(|p| g.victory_points(p)).collect(),
                    turns: g.turn,
                    seating,
                };
                results.lock().unwrap().push(r);
            });
        }
    });
    let mut games = Arc::try_unwrap(results).unwrap().into_inner().unwrap();
    games.sort_by_key(|g| (g.seed, g.seating.clone()));
    let mut per_slot: Vec<BotStats> = cfg
        .lineup
        .iter()
        .map(|name| BotStats {
            name: name.clone(),
            ..Default::default()
        })
        .collect();
    let mut unfinished = 0;
    let mut turns = 0u64;
    for g in &games {
        turns += g.turns as u64;
        if g.winner_seat.is_none() {
            unfinished += 1;
        }
        for (seat, &k) in g.seating.iter().enumerate() {
            per_slot[k].games += 1;
            per_slot[k].total_vp += g.vp[seat] as u64;
            if g.winner_seat == Some(seat as PlayerId) {
                per_slot[k].wins += 1;
            }
        }
    }
    TournamentResult {
        per_slot,
        avg_turns: turns as f64 / games.len().max(1) as f64,
        games,
        unfinished,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wilson_interval_contains_the_rate() {
        let (lo, hi) = wilson(30, 100);
        assert!(lo < 0.3 && 0.3 < hi);
        assert!((lo - 0.219).abs() < 0.01 && (hi - 0.396).abs() < 0.01);
    }

    #[test]
    fn every_bot_sits_in_every_seat_on_every_board() {
        let cfg = TournamentConfig {
            lineup: vec![
                "random".into(),
                "weighted".into(),
                "heuristic".into(),
                "heuristic".into(),
            ],
            boards: 3,
            first_seed: 1,
            threads: 2,
            max_turns: 400,
        };
        let r = run(&cfg);
        assert_eq!(r.games.len(), 12);
        for slot in &r.per_slot {
            assert_eq!(slot.games, 12);
        }
        for seed in 1..=3 {
            let mut seen = vec![vec![false; 4]; 4];
            for g in r.games.iter().filter(|g| g.seed == seed) {
                for (seat, &k) in g.seating.iter().enumerate() {
                    seen[k][seat] = true;
                }
            }
            assert!(seen.iter().flatten().all(|&x| x));
        }
    }

    #[test]
    fn tournaments_are_reproducible() {
        let cfg = TournamentConfig {
            lineup: vec![
                "heuristic".into(),
                "weighted".into(),
                "weighted".into(),
                "weighted".into(),
            ],
            boards: 4,
            first_seed: 50,
            threads: 3,
            max_turns: 400,
        };
        let a = run(&cfg);
        let b = run(&cfg);
        let wins = |r: &TournamentResult| r.per_slot.iter().map(|s| s.wins).collect::<Vec<_>>();
        assert_eq!(wins(&a), wins(&b));
    }
}
