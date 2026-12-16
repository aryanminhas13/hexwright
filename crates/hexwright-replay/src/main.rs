//! Replays every Colonist replay in a folder and reports where the engine agrees.
//!
//! Usage: hexwright-replay <folder-or-file>...

use std::path::PathBuf;

fn main() {
    let mut files: Vec<PathBuf> = Vec::new();
    for arg in std::env::args().skip(1) {
        let p = PathBuf::from(arg);
        if p.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(&p)
                .expect("read folder")
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "json"))
                .collect();
            v.sort();
            files.extend(v);
        } else {
            files.push(p);
        }
    }
    let (mut ok, mut total) = (0, 0);
    for f in &files {
        let text = std::fs::read_to_string(f).expect("read replay");
        let json: serde_json::Value = serde_json::from_str(&text).expect("parse replay");
        let report = hexwright_replay::import(&json["data"]);
        total += 1;
        let name = f.file_stem().unwrap().to_string_lossy();
        match &report.result {
            Ok(()) => {
                let same = report.colonist_winner == report.engine_winner;
                if same {
                    ok += 1;
                }
                println!(
                    "{name}  OK    {} events, {} actions, {} turns checked, winner {:?} (colonist {:?}){}",
                    report.events,
                    report.actions,
                    report.turns_checked,
                    report.engine_winner,
                    report.colonist_winner,
                    if same { "" } else { "  WINNER MISMATCH" }
                );
            }
            Err(d) => println!(
                "{name}  DIFF  after {} turns checked: {d}",
                report.turns_checked
            ),
        }
    }
    println!("\n{ok}/{total} games replayed with no differences");
}
