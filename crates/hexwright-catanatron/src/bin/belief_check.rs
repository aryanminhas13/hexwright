//! Checks the hand tracker on Catanatron games logged by tools/catanatron_truth.py.
//!
//! Usage: belief_check truth.jsonl

use std::collections::HashMap;
use std::io::BufRead;
use std::sync::Arc;

use hexwright_bots::belief::Belief;
use hexwright_catanatron::{ct_resource, decision, Layout, Recorder};
use hexwright_engine::{Board, ResourceSet};
use serde_json::{json, Value};

/// One seat's view of one game: board, rebuilt log, hand tracker.
type Seat = (Arc<Board>, Recorder, Option<Belief>);

fn main() {
    let path = std::env::args().nth(1).expect("truth.jsonl");
    let layout = Layout::load();
    let mut seats: HashMap<(String, String), Seat> = HashMap::new();
    let (mut checks, mut prob_sum, mut exact, mut zero, mut cards_off) =
        (0u64, 0f64, 0u64, 0u64, 0f64);
    let mut lost = 0u64;
    for line in std::io::BufReader::new(std::fs::File::open(path).unwrap()).lines() {
        let row: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let game = row["game"].as_str().unwrap().to_string();
        let truth: Vec<ResourceSet> = row["hands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| {
                let mut r = ResourceSet::EMPTY;
                for (i, name) in ["WOOD", "BRICK", "SHEEP", "WHEAT", "ORE"]
                    .iter()
                    .enumerate()
                {
                    r.add(&ResourceSet::single(
                        ct_resource(name),
                        h[i].as_u64().unwrap() as u8,
                    ));
                }
                r
            })
            .collect();
        for (color, view) in row["views"].as_object().unwrap() {
            let entry = seats
                .entry((game.clone(), color.clone()))
                .or_insert_with(|| (Arc::new(layout.board(&view["map"])), Recorder::new(), None));
            let msg = json!({"state": view, "color": color, "playable_actions": []});
            let before = entry.1.events_len();
            let d = decision(&layout, &entry.0, &mut entry.1, &msg);
            if let Ok(g) = std::env::var("TRACE") {
                if game.starts_with(&g) && color == "BLUE" {
                    for e in &d.view.events[before..] {
                        eprintln!("  {e:?}");
                    }
                    eprintln!(
                        "-- snapshot, bank {:?} real {:?}",
                        entry.1.bank(),
                        d.view.bank.0
                    );
                }
            }
            if std::env::var("DEBUG").is_ok() && entry.1.bank() != d.view.bank.0.map(|x| x as u32) {
                let recs = view["action_records"].as_array().unwrap();
                let tail: Vec<String> = recs[recs.len().saturating_sub(6)..]
                    .iter()
                    .map(|r| r.to_string())
                    .collect();
                eprintln!(
                    "BANK {game} {color} tracked {:?} real {:?}\n  {}",
                    entry.1.bank(),
                    d.view.bank.0,
                    tail.join("\n  ")
                );
            }
            if std::env::var("DEBUG").is_ok() && entry.1.robber() != Some(d.view.robber) {
                eprintln!(
                    "ROB {game} {color} tracked {:?} real {}",
                    entry.1.robber(),
                    d.view.robber
                );
            }
            if std::env::var("DEBUG").is_ok() {
                for (v, b) in d.view.buildings.iter().enumerate() {
                    if entry.1.buildings().get(&(v as u8)) != b.as_ref() {
                        eprintln!(
                            "BLD {game} {color} vertex {v}: tracked {:?} real {:?}",
                            entry.1.buildings().get(&(v as u8)),
                            b
                        );
                    }
                }
            }
            let belief = entry
                .2
                .get_or_insert_with(|| Belief::new(d.view.me, d.view.players.len()));
            belief.update(&d.view);
            for (o, hand) in truth.iter().enumerate() {
                if o == d.view.me as usize {
                    continue;
                }
                let p = belief.probability(o as u8, hand);
                checks += 1;
                prob_sum += p;
                exact += (p > 0.999) as u64;
                zero += (p == 0.0) as u64;
                lost += belief.lost[o] as u64;
                if p == 0.0 && std::env::var("DEBUG").is_ok() {
                    let recs = view["action_records"].as_array().unwrap();
                    let tail: Vec<String> = recs[recs.len().saturating_sub(8)..]
                        .iter()
                        .map(|r| r[0].to_string())
                        .collect();
                    eprintln!(
                        "{game} {color} seat {o} ruled out, true {:?}\n  {}",
                        hand.0,
                        tail.join("\n  ")
                    );
                }
                let e = belief.expected(o as u8);
                cards_off += (0..5).map(|i| (e[i] - hand.0[i] as f64).abs()).sum::<f64>() / 2.0;
            }
        }
    }
    let n = checks as f64;
    println!("{checks} checks");
    println!("probability on true hand: {:.1}%", 100.0 * prob_sum / n);
    println!("known exactly:            {:.1}%", 100.0 * exact as f64 / n);
    println!("true hand ruled out:      {:.1}%", 100.0 * zero as f64 / n);
    println!("tracker reset (lost):     {:.1}%", 100.0 * lost as f64 / n);
    println!("cards off per hand:       {:.2}", cards_off / n);
}
