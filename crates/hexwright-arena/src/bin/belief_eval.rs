//! How well does the belief tracker read hands in real expert games?
//!
//! Replays each Colonist game and, after every turn, runs a tracker from every
//! seat's point of view and scores it against the true hands.
//!
//! Usage: belief_eval <folder of replays>

use hexwright_bots::belief::Belief;

fn main() {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "data/replays".into());
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("read folder")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    let (mut checks, mut prob, mut exact, mut l1, mut lost, mut ruled_out) =
        (0u64, 0.0, 0u64, 0.0, 0u64, 0u64);
    let mut naive_l1 = 0.0;
    for f in &files {
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap();
        let mut beliefs: Vec<Belief> = Vec::new();
        hexwright_replay::import_with(&json["data"], &mut |g| {
            let n = g.num_players() as usize;
            if beliefs.is_empty() {
                beliefs = (0..n).map(|p| Belief::new(p as u8, n)).collect();
            }
            for me in 0..n as u8 {
                let view = g.view(me);
                let b = &mut beliefs[me as usize];
                b.update(&view);
                // The naive baseline: spread unknown cards evenly by what is missing from the bank.
                let mine = g.players[me as usize].hand.0;
                let pool: [f64; 5] =
                    std::array::from_fn(|r| (19 - g.bank.0[r] as i32 - mine[r] as i32) as f64);
                let mut others = 0u32;
                for o in 0..n as u8 {
                    if o != me {
                        others += g.players[o as usize].hand.total();
                    }
                }
                for o in 0..n as u8 {
                    if o == me {
                        continue;
                    }
                    let truth = g.players[o as usize].hand;
                    let p = b.probability(o, &truth);
                    checks += 1;
                    prob += p;
                    if p > 0.999 {
                        exact += 1;
                    }
                    if p == 0.0 {
                        ruled_out += 1;
                    }
                    if b.lost[o as usize] {
                        lost += 1;
                    }
                    let e = b.expected(o);
                    let share = if others > 0 {
                        truth.total() as f64 / others as f64
                    } else {
                        0.0
                    };
                    for r in 0..5 {
                        l1 += (e[r] - truth.0[r] as f64).abs();
                        naive_l1 += (pool[r] * share - truth.0[r] as f64).abs();
                    }
                }
            }
        });
    }
    let c = checks as f64;
    println!("games: {}, hand checks: {checks}", files.len());
    println!("probability on the true hand: {:.1}%", 100.0 * prob / c);
    println!(
        "hands known exactly:          {:.1}%",
        100.0 * exact as f64 / c
    );
    println!("cards off per hand (tracker): {:.2}", l1 / c);
    println!("cards off per hand (naive):   {:.2}", naive_l1 / c);
    println!("true hand ruled out:          {ruled_out}");
    println!("tracker lost:                 {lost}");
}
