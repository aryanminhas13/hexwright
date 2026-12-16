//! Usage: hexwright-arena [--boards N] [--seed S] [--threads T] BOT BOT BOT BOT
//! Bots: random, weighted-random, heuristic

use hexwright_arena::{run, TournamentConfig};

fn main() {
    let mut args = std::env::args().skip(1);
    let mut cfg = TournamentConfig {
        lineup: vec![],
        boards: 250,
        first_seed: 1,
        threads: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
        max_turns: 500,
    };
    while let Some(a) = args.next() {
        match a.as_str() {
            "--boards" => {
                cfg.boards = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .expect("--boards N")
            }
            "--seed" => {
                cfg.first_seed = args.next().and_then(|s| s.parse().ok()).expect("--seed S")
            }
            "--threads" => {
                cfg.threads = args
                    .next()
                    .and_then(|s| s.parse().ok())
                    .expect("--threads T")
            }
            name => cfg.lineup.push(name.to_string()),
        }
    }
    if cfg.lineup.len() < 2 || cfg.lineup.len() > 4 {
        eprintln!("give 2 to 4 bot names, e.g. heuristic weighted weighted weighted");
        std::process::exit(2);
    }
    let start = std::time::Instant::now();
    let r = run(&cfg);
    let fair = 1.0 / cfg.lineup.len() as f64;
    println!(
        "{} games ({} boards x {} seat rotations), {:.1}s, avg {:.0} turns, {} unfinished\n",
        r.games.len(),
        cfg.boards,
        cfg.lineup.len(),
        start.elapsed().as_secs_f64(),
        r.avg_turns,
        r.unfinished
    );
    println!(
        "{:<4} {:<18} {:>7} {:>9} {:>17} {:>7}",
        "slot", "bot", "games", "win rate", "95% interval", "avg VP"
    );
    for (i, s) in r.per_slot.iter().enumerate() {
        let (lo, hi) = s.wilson();
        let mark = if lo > fair {
            "  above fair share"
        } else if hi < fair {
            "  below fair share"
        } else {
            ""
        };
        println!(
            "{:<4} {:<18} {:>7} {:>8.1}% {:>7.1}% - {:>5.1}% {:>7.2}{}",
            i,
            s.name,
            s.games,
            100.0 * s.win_rate(),
            100.0 * lo,
            100.0 * hi,
            s.avg_vp(),
            mark
        );
    }
    println!("\nfair share: {:.1}%", 100.0 * fair);
}
