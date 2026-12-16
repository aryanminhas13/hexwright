//! Uses Aryan's OpeningLab evaluator for the opening draft and another bot after it.
//!
//! OpeningLab is a separate Python project (github.com/aryanminhas13/Catan-Placement-Bot)
//! that ranks opening placements with an explainable, expert-calibrated scorer.
//! `tools/openinglab_bridge.py` serves it over stdin/stdout. Set `OPENINGLAB_PATH`
//! to a checkout of OpeningLab. If the bridge cannot start or answer, the inner bot
//! places instead, so a missing checkout never breaks a game.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use hexwright_engine::board::{Harbor, Terrain};
use hexwright_engine::topology::topology;
use hexwright_engine::{Action, Building, EdgeId, Event, Phase, PlayerView, Resource, VertexId};
use serde_json::{json, Value};

use crate::Bot;

struct Bridge {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Bridge {
    fn start() -> Option<Bridge> {
        let repo = std::env::var("OPENINGLAB_PATH").ok()?;
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/openinglab_bridge.py"
        );
        let mut child = Command::new("python3")
            .arg("-I")
            .arg(script)
            .arg(repo)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .ok()?;
        let stdin = child.stdin.take()?;
        let stdout = BufReader::new(child.stdout.take()?);
        Some(Bridge {
            child,
            stdin,
            stdout,
        })
    }

    fn ask(&mut self, req: &Value) -> Option<Value> {
        writeln!(self.stdin, "{req}").ok()?;
        self.stdin.flush().ok()?;
        let mut line = String::new();
        self.stdout.read_line(&mut line).ok()?;
        let v: Value = serde_json::from_str(&line).ok()?;
        if v.get("error").is_some() {
            eprintln!("openinglab: {}", v["error"]);
            return None;
        }
        Some(v)
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct OpeningLabBot {
    inner: Box<dyn Bot>,
    bridge: Option<Bridge>,
    tried: bool,
    planned_road: Option<(VertexId, EdgeId)>,
    /// How many opening picks OpeningLab made (for reports and tests).
    pub picks: u32,
}

impl OpeningLabBot {
    pub fn new(inner: Box<dyn Bot>) -> Self {
        OpeningLabBot {
            inner,
            bridge: None,
            tried: false,
            planned_road: None,
            picks: 0,
        }
    }

    fn pick(&mut self, view: &PlayerView) -> Option<(VertexId, EdgeId)> {
        if !self.tried {
            self.tried = true;
            self.bridge = Bridge::start();
        }
        let req = request(view)?;
        let ans = self.bridge.as_mut()?.ask(&req)?;
        let topo = topology();
        let coord = |c: &Value| -> Option<(i32, i32)> {
            Some((c[0].as_i64()? as i32, c[1].as_i64()? as i32))
        };
        let pos = coord(&ans["vertex"])?;
        let v = topo.vertex_pos.iter().position(|&p| p == pos)? as VertexId;
        let (a, b) = (coord(&ans["edge"][0])?, coord(&ans["edge"][1])?);
        let e = topo.edge_vertices.iter().position(|[x, y]| {
            let (px, py) = (topo.vertex_pos[*x as usize], topo.vertex_pos[*y as usize]);
            (px == a && py == b) || (px == b && py == a)
        })? as EdgeId;
        Some((v, e))
    }
}

fn terrain_name(t: Terrain) -> &'static str {
    match t {
        Terrain::Hills => "brick",
        Terrain::Forest => "wood",
        Terrain::Pasture => "sheep",
        Terrain::Fields => "wheat",
        Terrain::Mountains => "ore",
        Terrain::Desert => "desert",
    }
}

fn harbor_name(h: Harbor) -> &'static str {
    match h {
        Harbor::Generic => "3:1",
        Harbor::Special(Resource::Brick) => "2:1 brick",
        Harbor::Special(Resource::Lumber) => "2:1 wood",
        Harbor::Special(Resource::Wool) => "2:1 sheep",
        Harbor::Special(Resource::Grain) => "2:1 wheat",
        Harbor::Special(Resource::Ore) => "2:1 ore",
    }
}

/// Builds the bridge request: the board plus every opening placement so far, in order.
fn request(view: &PlayerView) -> Option<Value> {
    let topo = topology();
    let board = &view.board;
    let pos = |v: VertexId| {
        let (x, y) = topo.vertex_pos[v as usize];
        json!([x, y])
    };
    let hexes: Vec<Value> = (0..topo.hex_center.len())
        .map(|h| {
            let (x, y) = topo.hex_center[h];
            json!({"center": [x, y], "resource": terrain_name(board.terrain[h]), "number": board.numbers[h]})
        })
        .collect();
    let ports: Vec<Value> = board
        .harbors
        .iter()
        .map(|&(e, h)| {
            let [a, b] = topo.edge_vertices[e as usize];
            json!({"vertices": [pos(a), pos(b)], "type": harbor_name(h)})
        })
        .collect();
    // Settlement and road events come in order during the opening.
    let mut placements = Vec::new();
    let mut pending: Option<(u8, VertexId)> = None;
    for ev in &view.events {
        match *ev {
            Event::Built {
                player,
                building: Building::Settlement,
                vertex,
            } => pending = Some((player, vertex)),
            Event::BuiltRoad { player, edge } => {
                let (p, v) = pending.take()?;
                if p != player {
                    return None;
                }
                let [a, b] = topo.edge_vertices[edge as usize];
                placements.push(json!({"player": p, "vertex": pos(v), "edge": [pos(a), pos(b)]}));
            }
            _ => {}
        }
    }
    let settlements = view.buildings.iter().filter(|b| b.is_some()).count();
    if placements.len() != settlements {
        return None; // events were not recorded; let the inner bot place
    }
    Some(
        json!({"hexes": hexes, "ports": ports, "players": view.players.len(), "placements": placements}),
    )
}

impl Bot for OpeningLabBot {
    fn name(&self) -> String {
        format!("openinglab+{}", self.inner.name())
    }

    fn act(&mut self, view: &PlayerView, legal: &[Action]) -> Action {
        match view.phase {
            Phase::SetupSettlement => {
                if let Some((v, e)) = self.pick(view) {
                    if legal.contains(&Action::BuildSettlement(v)) {
                        self.planned_road = Some((v, e));
                        self.picks += 1;
                        return Action::BuildSettlement(v);
                    }
                }
            }
            Phase::SetupRoad { settlement } => {
                if let Some((v, e)) = self.planned_road.take() {
                    if v == settlement && legal.contains(&Action::BuildRoad(e)) {
                        return Action::BuildRoad(e);
                    }
                }
            }
            _ => {}
        }
        self.inner.act(view, legal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HeuristicBot;
    use hexwright_engine::{Config, GameState};

    /// Runs only when OPENINGLAB_PATH points to an OpeningLab checkout.
    #[test]
    fn openinglab_makes_both_opening_picks() {
        if std::env::var("OPENINGLAB_PATH").is_err() {
            return;
        }
        let mut g = GameState::new(Config::default(), 11);
        let mut lab = OpeningLabBot::new(Box::new(HeuristicBot::new()));
        let mut others = HeuristicBot::new();
        while matches!(g.phase, Phase::SetupSettlement | Phase::SetupRoad { .. }) {
            let p = g.actor();
            let view = g.view(p);
            let legal = g.legal_actions();
            let a = if p == 2 {
                lab.act(&view, &legal)
            } else {
                others.act(&view, &legal)
            };
            g.apply(a).unwrap();
        }
        assert_eq!(lab.picks, 2);
    }
}
