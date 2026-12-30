//! Catanatron stdio bot: `catanatron-play --bot "HW=exec:hexwright-catanatron <bot>" ...`
//!
//! `<bot>` is any Hexwright bot name (default `openinglab+mcts`).

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::Arc;

use hexwright_bots::{by_name, Bot};
use hexwright_catanatron::{decision, Layout, Recorder};
use serde_json::{json, Value};

fn main() {
    let name = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "openinglab+mcts".into());
    let layout = Layout::load();
    let mut boards = HashMap::new();
    let mut bots: HashMap<String, Box<dyn Bot>> = HashMap::new();
    let mut recorders: HashMap<String, Recorder> = HashMap::new();
    let mut seed = 1u64;
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let game = msg["game_id"].as_str().unwrap_or("").to_string();
        match msg["type"].as_str().unwrap_or("") {
            "hello" => {
                writeln!(out, "{}", json!({"protocol_version": 1, "name": format!("hexwright:{name}"), "observe": false})).unwrap();
            }
            "before" => {
                boards.insert(game.clone(), Arc::new(layout.board(&msg["state"]["map"])));
                seed += 1;
                recorders.insert(game.clone(), Recorder::new());
                bots.insert(game, by_name(&name, seed).expect("unknown bot"));
            }
            "after" => {
                boards.remove(&game);
                bots.remove(&game);
                recorders.remove(&game);
            }
            "decide" => {
                let d = decision(
                    &layout,
                    &boards[&game],
                    recorders.get_mut(&game).unwrap(),
                    &msg,
                );
                let pick = if d.options.is_empty() {
                    eprintln!(
                        "hexwright: no mapped action among {}",
                        msg["playable_actions"]
                    );
                    msg["playable_actions"][0].clone()
                } else {
                    let legal: Vec<_> = d.options.iter().map(|(a, _)| *a).collect();
                    let bot = bots.get_mut(&game).unwrap();
                    let chosen = bot.act(&d.view, &legal);
                    // Prefer the cheapest Catanatron action standing for this choice
                    // (bank trades list one entry per ratio).
                    d.options
                        .iter()
                        .filter(|(a, _)| *a == chosen)
                        // A port trade leaves the unused slots null: more nulls, fewer cards paid.
                        .max_by_key(|(_, c)| c.to_string().matches("null").count())
                        .map(|(_, c)| c.clone())
                        .unwrap_or_else(|| d.options[0].1.clone())
                };
                writeln!(out, "{}", json!({"action": pick})).unwrap();
            }
            _ => {}
        }
        out.flush().unwrap();
    }
}
