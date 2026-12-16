//! Replays recorded Colonist games through the Hexwright engine.
//!
//! Each Colonist replay is an initial state plus a list of JSON merge patches
//! and log lines. The importer turns the log into engine actions, forces the
//! recorded dice, steals and card draws, and after every turn checks that the
//! engine's hands, bank, buildings, roads and robber match Colonist's. Any
//! difference is reported as a [`Divergence`], which is either an engine bug or
//! a rule difference worth knowing about.

pub mod colonist;

use std::collections::HashMap;

use colonist::{dev_card, int, ints, merge, resource, Coords};
use hexwright_engine::action::Building;
use hexwright_engine::topology::{NUM_EDGES, NUM_HEXES, NUM_VERTICES};
use hexwright_engine::*;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Divergence {
    /// Index of the Colonist event where the difference was found.
    pub event: usize,
    pub turn: u32,
    pub what: String,
}

impl std::fmt::Display for Divergence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "event {} (turn {}): {}",
            self.event, self.turn, self.what
        )
    }
}

#[derive(Debug)]
pub struct Report {
    pub events: usize,
    pub actions: usize,
    pub turns_checked: usize,
    pub colonist_winner: Option<PlayerId>,
    pub engine_winner: Option<PlayerId>,
    pub result: Result<(), Divergence>,
    /// The engine state when the import stopped.
    pub final_state: Option<GameState>,
}

struct LogLine {
    event: usize,
    text: Value,
}

struct Importer<'a> {
    coords: Coords,
    seat_of: HashMap<i64, PlayerId>,
    colors: Vec<i64>,
    tile_coords: HashMap<String, (i64, i64)>,
    corner_coords: HashMap<String, (i64, i64, i64)>,
    edge_coords: HashMap<String, (i64, i64, i64)>,
    game: GameState,
    state: Value,
    events: &'a [Value],
    logs: Vec<LogLine>,
    actions: usize,
    turns_checked: usize,
    event: usize,
}

type Res<T> = Result<T, String>;

fn coord_map(v: &Value, with_z: bool) -> HashMap<String, (i64, i64, i64)> {
    v.as_object()
        .map(|o| {
            o.iter()
                .map(|(k, c)| {
                    let z = if with_z { int(&c["z"]) } else { 0 };
                    (k.clone(), (int(&c["x"]), int(&c["y"]), z))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn hand_of(cards: &Value) -> ResourceSet {
    let mut s = ResourceSet::EMPTY;
    for c in ints(cards) {
        if let Some(r) = resource(c) {
            s.add(&ResourceSet::single(r, 1));
        }
    }
    s
}

impl<'a> Importer<'a> {
    fn new(data: &'a Value) -> Res<Importer<'a>> {
        let eh = &data["eventHistory"];
        let init = &eh["initialState"];
        let map = &init["mapState"];
        let coords = Coords::new();

        let colors: Vec<i64> = ints(&data["playOrder"]);
        if !(2..=4).contains(&colors.len()) {
            return Err(format!("unsupported player count {}", colors.len()));
        }
        let seat_of = colors
            .iter()
            .enumerate()
            .map(|(i, &c)| (c, i as PlayerId))
            .collect();

        let tiles = coord_map(&map["tileHexStates"], false);
        let mut terrain = [Terrain::Desert; NUM_HEXES];
        let mut numbers = [0u8; NUM_HEXES];
        for (k, t) in map["tileHexStates"].as_object().ok_or("no tiles")? {
            let (x, y, _) = tiles[k];
            let h = coords.hex(x, y).ok_or(format!("tile {x},{y} off board"))? as usize;
            terrain[h] = colonist::terrain(int(&t["type"]));
            numbers[h] = int(&t["diceNumber"]) as u8;
        }
        let mut harbors = Vec::new();
        for p in map["portEdgeStates"]
            .as_object()
            .ok_or("no ports")?
            .values()
        {
            let e = coords
                .edge(int(&p["x"]), int(&p["y"]), int(&p["z"]))
                .ok_or("port off board")?;
            let kind = colonist::harbor(int(&p["type"])).ok_or("unknown port type")?;
            harbors.push((e, kind));
        }
        let board = Board::from_parts(terrain, numbers, harbors);

        let settings = &data["gameSettings"];
        let config = Config {
            num_players: colors.len() as u8,
            points_to_win: settings["victoryPointsToWin"].as_u64().unwrap_or(10) as u8,
            discard_limit: settings["cardDiscardLimit"].as_u64().unwrap_or(7) as u8,
            max_trade_offers_per_turn: u8::MAX,
            record_events: true,
        };
        let mut game = GameState::with_board(config, board, Rng::new(0));
        let robber_tile = init["mechanicRobberState"]["locationTileIndex"].to_string();
        if let Some(&(x, y, _)) = tiles.get(&robber_tile) {
            game.robber = coords.hex(x, y).ok_or("robber off board")?;
        }

        let events = eh["events"].as_array().ok_or("no events")?;
        let mut logs = Vec::new();
        for (i, e) in events.iter().enumerate() {
            if let Some(o) = e["stateChange"]["gameLogState"].as_object() {
                let mut entries: Vec<(i64, &Value)> = o
                    .iter()
                    .filter(|(_, v)| !v.is_null())
                    .map(|(k, v)| (k.parse().unwrap_or(0), v))
                    .collect();
                entries.sort_by_key(|(k, _)| *k);
                for (_, v) in entries {
                    logs.push(LogLine {
                        event: i,
                        text: v["text"].clone(),
                    });
                }
            }
        }

        Ok(Importer {
            coords,
            seat_of,
            colors,
            tile_coords: tiles
                .into_iter()
                .map(|(k, (x, y, _))| (k, (x, y)))
                .collect(),
            corner_coords: coord_map(&map["tileCornerStates"], true),
            edge_coords: coord_map(&map["tileEdgeStates"], true),
            game,
            state: init.clone(),
            events,
            logs,
            actions: 0,
            turns_checked: 0,
            event: 0,
        })
    }

    fn seat(&self, color: &Value) -> Res<PlayerId> {
        self.seat_of
            .get(&int(color))
            .copied()
            .ok_or(format!("unknown player colour {color}"))
    }

    fn act(&mut self, a: Action) -> Res<()> {
        self.game.apply(a).map_err(|e| {
            format!(
                "engine rejected {a:?} in {:?} for seat {}: {e}",
                self.game.phase,
                self.game.actor()
            )
        })?;
        self.actions += 1;
        Ok(())
    }

    fn expect_actor(&self, seat: PlayerId) -> Res<()> {
        if self.game.actor() != seat {
            return Err(format!(
                "expected seat {seat} to act, engine says seat {}",
                self.game.actor()
            ));
        }
        Ok(())
    }

    /// The building or road this event placed for `color`.
    fn placed_piece(&self, sc: &Value, color: i64, piece: i64) -> Res<Action> {
        let map = &sc["mapState"];
        if piece == 0 {
            for (k, e) in map["tileEdgeStates"].as_object().into_iter().flatten() {
                if int(&e["owner"]) == color {
                    let (x, y, z) = self.edge_coords[k];
                    let id = self.coords.edge(x, y, z).ok_or("edge off board")?;
                    if self.game.roads[id as usize].is_none() {
                        return Ok(Action::BuildRoad(id));
                    }
                }
            }
            return Err("road log line without a new road".into());
        }
        let want = if piece == 3 { 2 } else { 1 };
        for (k, c) in map["tileCornerStates"].as_object().into_iter().flatten() {
            // A city upgrade patches only the building type; the owner is in the merged state.
            let owner = int(&self.state["mapState"]["tileCornerStates"][k]["owner"]);
            if owner == color && int(&c["buildingType"]) == want {
                let (x, y, z) = self.corner_coords[k];
                let id = self.coords.vertex(x, y, z).ok_or("corner off board")?;
                return Ok(if want == 2 {
                    Action::BuildCity(id)
                } else {
                    Action::BuildSettlement(id)
                });
            }
        }
        Err(format!(
            "build log line (piece {piece}) without a new building"
        ))
    }

    /// Finds a log line of `kind` that belongs to the action at `i`: within the
    /// next `within` lines and before the next action starts. Lines such as
    /// disconnect notices can sit in between and are skipped.
    fn look_ahead(&self, i: usize, kind: i64, within: usize) -> Option<usize> {
        const ACTIONS: [i64; 10] = [1, 4, 5, 10, 11, 20, 44, 55, 115, 116];
        for j in i + 1..(i + 1 + within).min(self.logs.len()) {
            let t = int(&self.logs[j].text["type"]);
            if t == kind {
                return Some(j);
            }
            if ACTIONS.contains(&t) {
                return None;
            }
        }
        None
    }

    fn handle(&mut self, i: usize) -> Res<()> {
        let t = self.logs[i].text.clone();
        let sc = self.events[self.logs[i].event]["stateChange"].clone();
        match int(&t["type"]) {
            // Placement (setup and road building) and normal building.
            4 | 5 => {
                let seat = self.seat(&t["playerColor"])?;
                self.expect_actor(seat)?;
                let a = self.placed_piece(&sc, int(&t["playerColor"]), int(&t["pieceEnum"]))?;
                self.act(a)?;
            }
            10 => {
                if self.game.phase != Phase::BeforeRoll {
                    return Err(format!("dice rolled in {:?}", self.game.phase));
                }
                let dice = (int(&t["firstDice"]) as u8, int(&t["secondDice"]) as u8);
                self.game.resolve_roll(dice);
                self.actions += 1;
            }
            55 => {
                let seat = self.seat(&t["playerColor"])?;
                for c in ints(&t["cardEnums"]) {
                    let r = resource(c).ok_or("bad discard card")?;
                    self.game
                        .apply_discard_for(seat, r)
                        .map_err(|e| format!("discard of {r:?} by seat {seat}: {e}"))?;
                    self.actions += 1;
                }
            }
            11 => {
                let seat = self.seat(&t["playerColor"])?;
                self.expect_actor(seat)?;
                let tile = self.state["mechanicRobberState"]["locationTileIndex"].to_string();
                let (x, y) = *self.tile_coords.get(&tile).ok_or("robber tile unknown")?;
                let hex = self.coords.hex(x, y).ok_or("robber off board")?;
                let mut victim = None;
                if let Some(j) = self.look_ahead(i, 16, 12) {
                    let s = &self.logs[j].text;
                    if int(&s["playerColorThief"]) == int(&t["playerColor"]) {
                        let v = self.seat(&s["playerColorVictim"])?;
                        let card = [14, 15]
                            .iter()
                            .filter_map(|&k| self.look_ahead(i, k, 12))
                            .flat_map(|k| ints(&self.logs[k].text["cardEnums"]))
                            .find_map(resource);
                        if let Some(r) = card {
                            self.game.force_next_steal(r);
                        }
                        victim = Some(v);
                    }
                }
                self.act(Action::MoveRobber { hex, victim })?;
            }
            1 => {
                let seat = self.seat(&t["playerColor"])?;
                self.expect_actor(seat)?;
                let color = int(&t["playerColor"]).to_string();
                let bought = &self.state["mechanicDevelopmentCardsState"]["players"][&color]
                    ["developmentCardsBoughtThisTurn"];
                let card = ints(bought)
                    .last()
                    .copied()
                    .and_then(dev_card)
                    .ok_or("unknown card bought")?;
                self.game.force_next_dev_card(card);
                self.act(Action::BuyDevCard)?;
            }
            20 => {
                let seat = self.seat(&t["playerColor"])?;
                self.expect_actor(seat)?;
                match dev_card(int(&t["cardEnum"])) {
                    Some(DevCard::Knight) => self.act(Action::PlayKnight)?,
                    Some(DevCard::RoadBuilding) => self.act(Action::PlayRoadBuilding)?,
                    Some(DevCard::Monopoly) => {
                        let j = self
                            .look_ahead(i, 86, 12)
                            .ok_or("monopoly without a result line")?;
                        let r = resource(int(&self.logs[j].text["cardEnum"]))
                            .ok_or("bad monopoly card")?;
                        self.act(Action::PlayMonopoly(r))?;
                    }
                    Some(DevCard::YearOfPlenty) => {
                        let j = self
                            .look_ahead(i, 21, 12)
                            .ok_or("year of plenty without a result line")?;
                        let cards: Vec<Resource> = ints(&self.logs[j].text["cardEnums"])
                            .into_iter()
                            .filter_map(resource)
                            .collect();
                        if cards.len() != 2 {
                            return Err(format!("year of plenty took {} cards", cards.len()));
                        }
                        self.act(Action::PlayYearOfPlenty(cards[0], cards[1]))?;
                    }
                    other => return Err(format!("played unexpected card {other:?}")),
                }
            }
            115 => {
                let a = self.seat(&t["playerColor"])?;
                let b = self.seat(&t["acceptingPlayerColor"])?;
                let given = hand_of(&t["givenCardEnums"]);
                let received = hand_of(&t["receivedCardEnums"]);
                let current = self.game.current;
                let (give, want, partner) = if a == current {
                    (given, received, b)
                } else if b == current {
                    (received, given, a)
                } else {
                    return Err("trade between two players who are not on turn".into());
                };
                self.act(Action::OfferTrade { give, want })?;
                while self.game.phase == Phase::TradeResponses {
                    let accept = self.game.actor() == partner;
                    self.act(Action::RespondToTrade { accept })?;
                }
                self.act(Action::ConfirmTrade(partner))?;
            }
            116 => {
                let seat = self.seat(&t["playerColor"])?;
                self.expect_actor(seat)?;
                let mut given = hand_of(&t["givenCardEnums"]);
                for get in ints(&t["receivedCardEnums"])
                    .into_iter()
                    .filter_map(resource)
                {
                    let ratios = self.game.players[seat as usize].trade_ratios;
                    let give = Resource::ALL
                        .into_iter()
                        .find(|&r| {
                            r != get && given.get(r) >= ratios[r.index()] && given.get(r) > 0
                        })
                        .ok_or(format!(
                            "bank trade {given} does not match ratios {ratios:?}"
                        ))?;
                    given.sub(&ResourceSet::single(give, ratios[give.index()]));
                    self.act(Action::BankTrade { give, get })?;
                }
                if !given.is_empty() {
                    return Err(format!("bank trade left {given} unexplained"));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Compares the engine with Colonist's state.
    fn compare(&self) -> Res<()> {
        let s = &self.state;
        for (seat, color) in self.colors.iter().enumerate() {
            let theirs = hand_of(&s["playerStates"][color.to_string()]["resourceCards"]["cards"]);
            let ours = self.game.players[seat].hand;
            if theirs != ours {
                return Err(format!(
                    "seat {seat} hand: colonist has {theirs}, engine has {ours}"
                ));
            }
        }
        let mut bank = ResourceSet::EMPTY;
        for n in 1..=5 {
            let r = resource(n).unwrap();
            bank.set(
                r,
                int(&s["bankState"]["resourceCards"][n.to_string()]) as u8,
            );
        }
        if bank != self.game.bank {
            return Err(format!(
                "bank: colonist has {bank}, engine has {}",
                self.game.bank
            ));
        }
        let mut buildings = [None; NUM_VERTICES];
        for (k, c) in s["mapState"]["tileCornerStates"]
            .as_object()
            .into_iter()
            .flatten()
        {
            if c.get("owner").is_some() {
                let (x, y, z) = self.corner_coords[k];
                let v = self.coords.vertex(x, y, z).ok_or("corner off board")?;
                let kind = if int(&c["buildingType"]) == 2 {
                    Building::City
                } else {
                    Building::Settlement
                };
                buildings[v as usize] = Some((self.seat(&c["owner"])?, kind));
            }
        }
        if buildings != self.game.buildings {
            return Err("buildings differ".into());
        }
        let mut roads = [None; NUM_EDGES];
        for (k, e) in s["mapState"]["tileEdgeStates"]
            .as_object()
            .into_iter()
            .flatten()
        {
            if e.get("owner").is_some() {
                let (x, y, z) = self.edge_coords[k];
                let id = self.coords.edge(x, y, z).ok_or("edge off board")?;
                roads[id as usize] = Some(self.seat(&e["owner"])?);
            }
        }
        if roads != self.game.roads {
            return Err("roads differ".into());
        }
        let tile = s["mechanicRobberState"]["locationTileIndex"].to_string();
        if let Some(&(x, y)) = self.tile_coords.get(&tile) {
            if self.coords.hex(x, y) != Some(self.game.robber) {
                return Err("robber position differs".into());
            }
        }
        Ok(())
    }

    fn run(&mut self, observer: &mut dyn FnMut(&GameState)) -> Res<()> {
        let mut li = 0;
        for ei in 0..self.events.len() {
            self.event = ei;
            let before = int(&self.state["currentState"]["completedTurns"]);
            let in_setup = matches!(
                self.game.phase,
                Phase::SetupSettlement | Phase::SetupRoad { .. }
            );
            let sc = self.events[ei]["stateChange"].clone();
            merge(&mut self.state, &sc);
            while li < self.logs.len() && self.logs[li].event == ei {
                if self.game.is_over() {
                    return Ok(());
                }
                self.handle(li)?;
                li += 1;
            }
            let after = int(&self.state["currentState"]["completedTurns"]);
            if after > before && !in_setup && !self.game.is_over() {
                if self.game.phase != Phase::Main {
                    return Err(format!("turn ended in {:?}", self.game.phase));
                }
                self.act(Action::EndTurn)?;
                self.compare()?;
                self.turns_checked += 1;
                observer(&self.game);
            }
            if self.game.is_over() {
                break;
            }
        }
        if self.game.is_over() {
            self.compare()?;
        }
        Ok(())
    }
}

fn colonist_winner(data: &Value, seat_of: &HashMap<i64, PlayerId>) -> Option<PlayerId> {
    data["eventHistory"]["endGameState"]["players"]
        .as_object()?
        .values()
        .find(|p| p["winningPlayer"].as_bool() == Some(true))
        .and_then(|p| seat_of.get(&int(&p["color"])).copied())
}

/// Replays one Colonist replay (the `data` object of the replay JSON).
pub fn import(data: &Value) -> Report {
    import_with(data, &mut |_| {})
}

/// Like `import`, calling `observer` with the engine state after every checked turn.
pub fn import_with(data: &Value, observer: &mut dyn FnMut(&GameState)) -> Report {
    let mut imp = match Importer::new(data) {
        Ok(i) => i,
        Err(e) => {
            return Report {
                events: 0,
                actions: 0,
                turns_checked: 0,
                colonist_winner: None,
                engine_winner: None,
                result: Err(Divergence {
                    event: 0,
                    turn: 0,
                    what: e,
                }),
                final_state: None,
            }
        }
    };
    let result = imp.run(observer).map_err(|what| Divergence {
        event: imp.event,
        turn: imp.game.turn,
        what,
    });
    Report {
        events: imp.events.len(),
        actions: imp.actions,
        turns_checked: imp.turns_checked,
        colonist_winner: colonist_winner(data, &imp.seat_of),
        engine_winner: imp.game.winner(),
        result,
        final_state: Some(imp.game),
    }
}
