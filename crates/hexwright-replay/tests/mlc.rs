//! Replays any Colonist games found in `data/replays/` (kept out of git) and
//! requires the engine to match them exactly. Skips when the folder is empty.

#[test]
fn recorded_games_match_the_engine() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/replays");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("no replays in {}, skipping", dir.display());
        return;
    };
    let mut n = 0;
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let r = hexwright_replay::import(&json["data"]);
        assert!(
            r.result.is_ok(),
            "{}: {}",
            path.display(),
            r.result.unwrap_err()
        );
        assert_eq!(r.engine_winner, r.colonist_winner, "{}", path.display());
        n += 1;
    }
    eprintln!("{n} recorded games matched");
}
