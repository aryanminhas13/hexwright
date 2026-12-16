//! Rule checks, state transitions and legal-move generation.

use crate::action::{Action, Building, DevCard, Event, PlayerId, RuleError};
use crate::resources::{
    Resource, ResourceSet, CITY_COST, DEV_CARD_COST, ROAD_COST, SETTLEMENT_COST,
};
use crate::state::{GameState, Phase, TradeOffer, MAX_PLAYERS};
use crate::topology::{topology, EdgeId, HexId, VertexId, NUM_EDGES, NUM_HEXES, NUM_VERTICES};

type R = Result<(), RuleError>;

fn ensure(cond: bool, err: RuleError) -> R {
    if cond {
        Ok(())
    } else {
        Err(err)
    }
}

impl GameState {
    // ---------- placement helpers ----------

    fn distance_ok(&self, v: VertexId) -> bool {
        topology().vertex_neighbors[v as usize]
            .iter()
            .all(|&n| self.buildings[n as usize].is_none())
    }

    fn touches_own_road(&self, p: PlayerId, v: VertexId) -> bool {
        topology().vertex_edges[v as usize]
            .iter()
            .any(|&e| self.roads[e as usize] == Some(p))
    }

    /// A road connects if either end has `p`'s building, or `p`'s road through a
    /// corner not occupied by an opponent.
    fn road_connects(&self, p: PlayerId, e: EdgeId) -> bool {
        let topo = topology();
        topo.edge_vertices[e as usize]
            .iter()
            .any(|&v| match self.buildings[v as usize] {
                Some((o, _)) if o == p => true,
                Some(_) => false,
                None => topo.vertex_edges[v as usize]
                    .iter()
                    .any(|&f| f != e && self.roads[f as usize] == Some(p)),
            })
    }

    fn can_place_road(&self, p: PlayerId, e: EdgeId) -> R {
        ensure((e as usize) < NUM_EDGES, RuleError::NotConnected)?;
        ensure(
            self.players[p as usize].roads_left > 0,
            RuleError::NoPiecesLeft,
        )?;
        ensure(self.roads[e as usize].is_none(), RuleError::Occupied)?;
        ensure(self.road_connects(p, e), RuleError::NotConnected)
    }

    fn any_road_placeable(&self, p: PlayerId) -> bool {
        (0..NUM_EDGES as EdgeId).any(|e| self.can_place_road(p, e).is_ok())
    }

    fn can_play_dev(&self, p: PlayerId, card: DevCard) -> R {
        ensure(!self.played_dev_this_turn, RuleError::AlreadyPlayedDevCard)?;
        ensure(
            self.players[p as usize].dev_cards[card.index()] > 0,
            RuleError::DevCardUnavailable,
        )
    }

    // ---------- validation ----------

    /// Checks whether `action` is legal for the player who must act now.
    pub fn check(&self, action: &Action) -> R {
        use Action::*;
        let p = self.actor();
        let ps = &self.players[p as usize];
        match (self.phase, *action) {
            (Phase::GameOver { .. }, _) => Err(RuleError::GameOver),

            (Phase::SetupSettlement, BuildSettlement(v)) => {
                ensure((v as usize) < NUM_VERTICES, RuleError::Occupied)?;
                ensure(self.buildings[v as usize].is_none(), RuleError::Occupied)?;
                ensure(self.distance_ok(v), RuleError::TooCloseToBuilding)
            }
            (Phase::SetupRoad { settlement }, BuildRoad(e)) => {
                ensure((e as usize) < NUM_EDGES, RuleError::NotConnected)?;
                ensure(self.roads[e as usize].is_none(), RuleError::Occupied)?;
                ensure(
                    topology().edge_vertices[e as usize].contains(&settlement),
                    RuleError::NotConnected,
                )
            }

            (Phase::BeforeRoll, RollDice) => Ok(()),
            (Phase::BeforeRoll | Phase::Main, PlayKnight) => self.can_play_dev(p, DevCard::Knight),

            (Phase::Main, BuildRoad(e)) => {
                ensure(ps.hand.contains(&ROAD_COST), RuleError::CannotAfford)?;
                self.can_place_road(p, e)
            }
            (Phase::Main, BuildSettlement(v)) => {
                ensure((v as usize) < NUM_VERTICES, RuleError::Occupied)?;
                ensure(ps.hand.contains(&SETTLEMENT_COST), RuleError::CannotAfford)?;
                ensure(ps.settlements_left > 0, RuleError::NoPiecesLeft)?;
                ensure(self.buildings[v as usize].is_none(), RuleError::Occupied)?;
                ensure(self.distance_ok(v), RuleError::TooCloseToBuilding)?;
                ensure(self.touches_own_road(p, v), RuleError::NotConnected)
            }
            (Phase::Main, BuildCity(v)) => {
                ensure((v as usize) < NUM_VERTICES, RuleError::NotYourSettlement)?;
                ensure(ps.hand.contains(&CITY_COST), RuleError::CannotAfford)?;
                ensure(ps.cities_left > 0, RuleError::NoPiecesLeft)?;
                ensure(
                    self.buildings[v as usize] == Some((p, Building::Settlement)),
                    RuleError::NotYourSettlement,
                )
            }
            (Phase::Main, BuyDevCard) => {
                ensure(ps.hand.contains(&DEV_CARD_COST), RuleError::CannotAfford)?;
                ensure(!self.dev_deck.is_empty(), RuleError::DeckEmpty)
            }
            (Phase::BeforeRoll | Phase::Main, PlayRoadBuilding) => {
                self.can_play_dev(p, DevCard::RoadBuilding)
            }
            (Phase::BeforeRoll | Phase::Main, PlayYearOfPlenty(a, b)) => {
                self.can_play_dev(p, DevCard::YearOfPlenty)?;
                let mut want = ResourceSet::single(a, 1);
                want.add(&ResourceSet::single(b, 1));
                ensure(self.bank.contains(&want), RuleError::BankEmpty)
            }
            (Phase::BeforeRoll | Phase::Main, PlayMonopoly(_)) => {
                self.can_play_dev(p, DevCard::Monopoly)
            }
            (Phase::Main, BankTrade { give, get }) => {
                ensure(give != get, RuleError::InvalidTrade)?;
                ensure(
                    ps.hand.get(give) >= ps.trade_ratios[give.index()],
                    RuleError::CannotAfford,
                )?;
                ensure(self.bank.get(get) > 0, RuleError::BankEmpty)
            }
            (Phase::Main, OfferTrade { give, want }) => {
                ensure(
                    self.trade_offers_this_turn < self.config.max_trade_offers_per_turn,
                    RuleError::TradeLimitReached,
                )?;
                ensure(
                    !give.is_empty() && !want.is_empty() && give.disjoint(&want),
                    RuleError::InvalidTrade,
                )?;
                ensure(ps.hand.contains(&give), RuleError::CannotAfford)
            }
            (Phase::Main, EndTurn) => Ok(()),

            (Phase::Discard, Discard(r)) => ensure(ps.hand.get(r) > 0, RuleError::NoCardToDiscard),

            (Phase::MoveRobber, MoveRobber { hex, victim }) => {
                ensure((hex as usize) < NUM_HEXES, RuleError::RobberMustMove)?;
                ensure(hex != self.robber, RuleError::RobberMustMove)?;
                let candidates = self.robbable_players(hex, p);
                match victim {
                    Some(v) => ensure(candidates.contains(&v), RuleError::InvalidVictim),
                    None => ensure(candidates.is_empty(), RuleError::InvalidVictim),
                }
            }

            (Phase::RoadBuilding { .. }, BuildRoad(e)) => self.can_place_road(p, e),

            (Phase::TradeResponses, RespondToTrade { accept }) => {
                let offer = self.trade.as_ref().expect("open offer");
                ensure(
                    !accept || ps.hand.contains(&offer.want),
                    RuleError::CannotAfford,
                )
            }
            (Phase::TradeChoosePartner, ConfirmTrade(partner)) => {
                let offer = self.trade.as_ref().expect("open offer");
                ensure(
                    (partner as usize) < self.players.len()
                        && offer.responses[partner as usize] == Some(true),
                    RuleError::InvalidTrade,
                )?;
                // Hands cannot change between an answer and the confirmation in a real
                // game, but a state rebuilt from a player's view may guess hands that
                // no longer cover an accepted offer. Re-check both sides.
                ensure(
                    self.players[offer.from as usize].hand.contains(&offer.give)
                        && self.players[partner as usize].hand.contains(&offer.want),
                    RuleError::CannotAfford,
                )
            }
            (Phase::TradeChoosePartner, CancelTrade) => Ok(()),

            _ => Err(RuleError::WrongPhase),
        }
    }

    // ---------- transitions ----------

    /// Applies `action` for the player who must act now, or returns why it is illegal.
    pub fn apply(&mut self, action: Action) -> R {
        self.check(&action)?;
        self.apply_unchecked(action);
        Ok(())
    }

    fn apply_unchecked(&mut self, action: Action) {
        use Action::*;
        let p = self.actor();
        let pi = p as usize;
        match action {
            BuildSettlement(v) => {
                let setup = self.phase == Phase::SetupSettlement;
                if !setup {
                    self.pay(p, &SETTLEMENT_COST);
                }
                self.buildings[v as usize] = Some((p, Building::Settlement));
                self.players[pi].settlements_left -= 1;
                self.add_harbor(p, v);
                self.emit(Event::Built {
                    player: p,
                    building: Building::Settlement,
                    vertex: v,
                });
                if setup {
                    self.phase = Phase::SetupRoad { settlement: v };
                } else {
                    // A new settlement can cut an opponent's road.
                    self.update_longest_road();
                }
            }
            BuildCity(v) => {
                self.pay(p, &CITY_COST);
                self.buildings[v as usize] = Some((p, Building::City));
                self.players[pi].cities_left -= 1;
                self.players[pi].settlements_left += 1;
                self.emit(Event::Built {
                    player: p,
                    building: Building::City,
                    vertex: v,
                });
            }
            BuildRoad(e) => {
                if self.phase == Phase::Main {
                    self.pay(p, &ROAD_COST);
                }
                self.roads[e as usize] = Some(p);
                self.players[pi].roads_left -= 1;
                self.emit(Event::BuiltRoad { player: p, edge: e });
                self.update_longest_road();
                match self.phase {
                    Phase::SetupRoad { settlement } => self.finish_setup_step(settlement),
                    Phase::RoadBuilding { roads_left } => {
                        let left = roads_left - 1;
                        self.phase = if left > 0 && self.any_road_placeable(p) {
                            Phase::RoadBuilding { roads_left: left }
                        } else {
                            self.turn_phase()
                        };
                    }
                    _ => {}
                }
            }
            RollDice => {
                let dice = (self.rng.die(), self.rng.die());
                self.resolve_roll(dice);
            }
            BuyDevCard => {
                self.pay(p, &DEV_CARD_COST);
                let card = match self.forced_dev_card.take() {
                    Some(c) => {
                        let i = self
                            .dev_deck
                            .iter()
                            .position(|&d| d == c)
                            .expect("forced card in deck");
                        self.dev_deck.swap_remove(i)
                    }
                    None => self.dev_deck.pop().expect("deck checked"),
                };
                self.players[pi].new_dev_cards[card.index()] += 1;
                self.emit(Event::BoughtDevCard {
                    player: p,
                    card: Some(card),
                });
            }
            PlayKnight => {
                self.use_dev(p, DevCard::Knight);
                self.players[pi].knights_played += 1;
                let k = self.players[pi].knights_played;
                let beats_holder = match self.largest_army_holder {
                    None => true,
                    Some(h) => h != p && k > self.players[h as usize].knights_played,
                };
                if k >= 3 && beats_holder {
                    self.largest_army_holder = Some(p);
                    self.emit(Event::LargestArmyChanged {
                        holder: p,
                        knights: k,
                    });
                }
                self.phase = Phase::MoveRobber;
            }
            PlayRoadBuilding => {
                self.use_dev(p, DevCard::RoadBuilding);
                let n = self.players[pi].roads_left.min(2);
                self.phase = if n > 0 && self.any_road_placeable(p) {
                    Phase::RoadBuilding { roads_left: n }
                } else {
                    self.turn_phase()
                };
            }
            PlayYearOfPlenty(a, b) => {
                self.use_dev(p, DevCard::YearOfPlenty);
                let mut got = ResourceSet::single(a, 1);
                got.add(&ResourceSet::single(b, 1));
                self.bank.sub(&got);
                self.players[pi].hand.add(&got);
                self.emit(Event::YearOfPlenty {
                    player: p,
                    resources: got,
                });
            }
            PlayMonopoly(r) => {
                self.use_dev(p, DevCard::Monopoly);
                let mut taken = 0;
                for o in 0..self.players.len() {
                    if o != pi {
                        let n = self.players[o].hand.get(r);
                        self.players[o].hand.set(r, 0);
                        taken += n;
                    }
                }
                let have = self.players[pi].hand.get(r);
                self.players[pi].hand.set(r, have + taken);
                self.emit(Event::Monopoly {
                    player: p,
                    resource: r,
                    taken,
                });
            }
            Discard(r) => {
                let one = ResourceSet::single(r, 1);
                self.players[pi].hand.sub(&one);
                self.bank.add(&one);
                self.discard_remaining[pi] -= 1;
                self.emit(Event::Discarded {
                    player: p,
                    resource: r,
                });
                if self.discard_remaining.iter().all(|&n| n == 0) {
                    self.phase = Phase::MoveRobber;
                }
            }
            MoveRobber { hex, victim } => {
                self.robber = hex;
                self.emit(Event::RobberMoved { player: p, hex });
                if let Some(v) = victim {
                    let hand = self.players[v as usize].hand;
                    let forced = self.forced_steal.take().filter(|&r| hand.get(r) > 0);
                    let mut pick = match forced {
                        Some(r) => Resource::ALL[..r.index()]
                            .iter()
                            .map(|&x| hand.get(x) as u32)
                            .sum(),
                        None => self.rng.below(hand.total()),
                    };
                    let r = Resource::ALL
                        .into_iter()
                        .find(|&r| {
                            let n = hand.get(r) as u32;
                            if pick < n {
                                true
                            } else {
                                pick -= n;
                                false
                            }
                        })
                        .expect("victim has cards");
                    let one = ResourceSet::single(r, 1);
                    self.players[v as usize].hand.sub(&one);
                    self.players[pi].hand.add(&one);
                    self.emit(Event::Stole {
                        thief: p,
                        victim: v,
                        resource: Some(r),
                    });
                }
                self.phase = if self.rolled_this_turn {
                    Phase::Main
                } else {
                    Phase::BeforeRoll
                };
            }
            BankTrade { give, get } => {
                let gave = ResourceSet::single(give, self.players[pi].trade_ratios[give.index()]);
                self.players[pi].hand.sub(&gave);
                self.bank.add(&gave);
                self.bank.sub(&ResourceSet::single(get, 1));
                self.players[pi].hand.add(&ResourceSet::single(get, 1));
                self.emit(Event::BankTraded {
                    player: p,
                    gave,
                    got: get,
                });
            }
            OfferTrade { give, want } => {
                self.trade_offers_this_turn += 1;
                let mut responses = [None; MAX_PLAYERS];
                responses[pi] = Some(false);
                for (o, slot) in responses.iter_mut().enumerate() {
                    if o >= self.players.len() {
                        *slot = Some(false);
                    }
                }
                self.trade = Some(TradeOffer {
                    from: p,
                    give,
                    want,
                    responses,
                });
                self.emit(Event::TradeOffered {
                    player: p,
                    give,
                    want,
                });
                self.phase = Phase::TradeResponses;
            }
            RespondToTrade { accept } => {
                let offer = self.trade.as_mut().expect("open offer");
                offer.responses[pi] = Some(accept);
                let all_in = offer.responses.iter().all(|r| r.is_some());
                let anyone = (0..MAX_PLAYERS)
                    .any(|o| o != offer.from as usize && offer.responses[o] == Some(true));
                self.emit(Event::TradeResponse { player: p, accept });
                if all_in {
                    if anyone {
                        self.phase = Phase::TradeChoosePartner;
                    } else {
                        self.trade = None;
                        self.emit(Event::TradeCancelled {
                            player: self.current,
                        });
                        self.phase = Phase::Main;
                    }
                }
            }
            ConfirmTrade(partner) => {
                let offer = self.trade.take().expect("open offer");
                let (a, b) = (offer.from as usize, partner as usize);
                self.players[a].hand.sub(&offer.give);
                self.players[b].hand.add(&offer.give);
                self.players[b].hand.sub(&offer.want);
                self.players[a].hand.add(&offer.want);
                self.emit(Event::Traded {
                    offerer: offer.from,
                    partner,
                    gave: offer.give,
                    got: offer.want,
                });
                self.phase = Phase::Main;
            }
            CancelTrade => {
                self.trade = None;
                self.emit(Event::TradeCancelled { player: p });
                self.phase = Phase::Main;
            }
            EndTurn => {
                let ps = &mut self.players[pi];
                for i in 0..5 {
                    ps.dev_cards[i] += ps.new_dev_cards[i];
                    ps.new_dev_cards[i] = 0;
                }
                self.emit(Event::TurnEnded { player: p });
                self.current = (self.current + 1) % self.num_players();
                self.turn += 1;
                self.rolled_this_turn = false;
                self.played_dev_this_turn = false;
                self.trade_offers_this_turn = 0;
                self.phase = Phase::BeforeRoll;
            }
        }
        self.check_victory();
    }

    /// Resolves a dice roll. Public so a replay importer can force known dice.
    pub fn resolve_roll(&mut self, dice: (u8, u8)) {
        let p = self.current;
        self.rolled_this_turn = true;
        self.last_roll = Some(dice);
        self.emit(Event::Rolled { player: p, dice });
        let total = dice.0 + dice.1;
        if total == 7 {
            let limit = self.config.discard_limit as u32;
            let mut any = false;
            for (i, ps) in self.players.iter().enumerate() {
                let n = ps.hand.total();
                self.discard_remaining[i] = if n > limit { (n / 2) as u8 } else { 0 };
                any |= n > limit;
            }
            self.phase = if any {
                Phase::Discard
            } else {
                Phase::MoveRobber
            };
            return;
        }
        let topo = topology();
        let mut gains = vec![ResourceSet::EMPTY; self.players.len()];
        for &h in &self.board.hexes_by_number[total as usize] {
            if h == self.robber {
                continue;
            }
            let r = self.board.terrain[h as usize]
                .resource()
                .expect("numbered hex");
            for &v in &topo.hex_vertices[h as usize] {
                if let Some((o, b)) = self.buildings[v as usize] {
                    let n = if b == Building::City { 2 } else { 1 };
                    let have = gains[o as usize].get(r);
                    gains[o as usize].set(r, have + n);
                }
            }
        }
        // If the bank cannot pay everyone a resource, nobody gets it,
        // unless only one player is owed it (they get what is left).
        for r in Resource::ALL {
            let owed: u32 = gains.iter().map(|g| g.get(r) as u32).sum();
            if owed > self.bank.get(r) as u32 {
                let receivers = gains.iter().filter(|g| g.get(r) > 0).count();
                for g in gains.iter_mut() {
                    if receivers == 1 && g.get(r) > 0 {
                        g.set(r, self.bank.get(r));
                    } else {
                        g.set(r, 0);
                    }
                }
            }
        }
        for (i, g) in gains.into_iter().enumerate() {
            if !g.is_empty() {
                self.bank.sub(&g);
                self.players[i].hand.add(&g);
                self.emit(Event::Produced {
                    player: i as PlayerId,
                    resources: g,
                });
            }
        }
        self.phase = Phase::Main;
    }

    /// The phase to return to after an interruption (robber, road building).
    fn turn_phase(&self) -> Phase {
        if self.rolled_this_turn {
            Phase::Main
        } else {
            Phase::BeforeRoll
        }
    }

    /// Discard for a specific player. During a discard any player who still owes
    /// cards may go; `apply` uses `actor()`'s fixed order, the importer uses this.
    pub fn apply_discard_for(&mut self, player: PlayerId, r: Resource) -> R {
        ensure(self.phase == Phase::Discard, RuleError::WrongPhase)?;
        let pi = player as usize;
        ensure(
            pi < self.players.len()
                && self.discard_remaining[pi] > 0
                && self.players[pi].hand.get(r) > 0,
            RuleError::NoCardToDiscard,
        )?;
        let one = ResourceSet::single(r, 1);
        self.players[pi].hand.sub(&one);
        self.bank.add(&one);
        self.discard_remaining[pi] -= 1;
        self.emit(Event::Discarded {
            player,
            resource: r,
        });
        if self.discard_remaining.iter().all(|&n| n == 0) {
            self.phase = Phase::MoveRobber;
        }
        Ok(())
    }

    /// Makes the next development card bought be `card` (for replaying recorded games).
    pub fn force_next_dev_card(&mut self, card: DevCard) {
        self.forced_dev_card = Some(card);
    }

    /// Makes the next steal take `r` (for replaying recorded games).
    pub fn force_next_steal(&mut self, r: Resource) {
        self.forced_steal = Some(r);
    }

    fn pay(&mut self, p: PlayerId, cost: &ResourceSet) {
        self.players[p as usize].hand.sub(cost);
        self.bank.add(cost);
    }

    fn use_dev(&mut self, p: PlayerId, card: DevCard) {
        self.players[p as usize].dev_cards[card.index()] -= 1;
        self.players[p as usize].played_dev_cards[card.index()] += 1;
        self.played_dev_this_turn = true;
        self.emit(Event::PlayedDevCard { player: p, card });
    }

    fn finish_setup_step(&mut self, settlement: VertexId) {
        let n = self.num_players();
        if self.setup_step >= n {
            // Second placement pays out its neighbouring hexes.
            let mut got = ResourceSet::EMPTY;
            for &h in &topology().vertex_hexes[settlement as usize] {
                if let Some(r) = self.board.terrain[h as usize].resource() {
                    got.add(&ResourceSet::single(r, 1));
                }
            }
            self.bank.sub(&got);
            self.players[self.current as usize].hand.add(&got);
            if !got.is_empty() {
                self.emit(Event::Produced {
                    player: self.current,
                    resources: got,
                });
            }
        }
        self.setup_step += 1;
        let s = self.setup_step;
        if s == 2 * n {
            self.current = 0;
            self.phase = Phase::BeforeRoll;
        } else {
            self.current = if s < n { s } else { 2 * n - 1 - s };
            self.phase = Phase::SetupSettlement;
        }
    }

    fn update_longest_road(&mut self) {
        let lens: Vec<u8> = (0..self.num_players())
            .map(|p| self.longest_road_length(p))
            .collect();
        for (i, &l) in lens.iter().enumerate() {
            self.players[i].longest_road = l;
        }
        let max = *lens.iter().max().unwrap_or(&0);
        if let Some(h) = self.longest_road_holder {
            if lens[h as usize] >= 5 && lens[h as usize] == max {
                return;
            }
        }
        let leaders: Vec<usize> = (0..lens.len()).filter(|&i| lens[i] == max).collect();
        let new = if max >= 5 && leaders.len() == 1 {
            Some(leaders[0] as PlayerId)
        } else {
            None
        };
        if new != self.longest_road_holder {
            self.longest_road_holder = new;
            self.emit(Event::LongestRoadChanged {
                holder: new,
                length: max,
            });
        }
    }

    fn check_victory(&mut self) {
        if self.is_over() || matches!(self.phase, Phase::SetupSettlement | Phase::SetupRoad { .. })
        {
            return;
        }
        let p = self.current;
        let vp = self.victory_points(p);
        if vp >= self.config.points_to_win {
            self.emit(Event::GameWon {
                player: p,
                points: vp,
            });
            self.phase = Phase::GameOver { winner: p };
        }
    }

    // ---------- move generation ----------

    /// Every legal action for the player who must act now.
    ///
    /// Player-to-player offers are limited to one-for-one swaps here to keep the
    /// branching factor small; `apply` accepts any offer that passes `check`.
    pub fn legal_actions(&self) -> Vec<Action> {
        use Action::*;
        let p = self.actor();
        let mut cands: Vec<Action> = Vec::new();
        match self.phase {
            Phase::GameOver { .. } => return cands,
            Phase::SetupSettlement => {
                cands.extend((0..NUM_VERTICES as VertexId).map(BuildSettlement))
            }
            Phase::SetupRoad { settlement } => cands.extend(
                topology().vertex_edges[settlement as usize]
                    .iter()
                    .map(|&e| BuildRoad(e)),
            ),
            Phase::BeforeRoll => {
                cands.extend([RollDice, PlayKnight, PlayRoadBuilding]);
                if !self.played_dev_this_turn {
                    for (i, &a) in Resource::ALL.iter().enumerate() {
                        for &b in &Resource::ALL[i..] {
                            cands.push(PlayYearOfPlenty(a, b));
                        }
                        cands.push(PlayMonopoly(a));
                    }
                }
            }
            Phase::Main => {
                let ps = &self.players[p as usize];
                if ps.hand.contains(&ROAD_COST) {
                    cands.extend((0..NUM_EDGES as EdgeId).map(BuildRoad));
                }
                if ps.hand.contains(&SETTLEMENT_COST) {
                    cands.extend((0..NUM_VERTICES as VertexId).map(BuildSettlement));
                }
                if ps.hand.contains(&CITY_COST) {
                    cands.extend(
                        (0..NUM_VERTICES as VertexId)
                            .filter(|&v| {
                                self.buildings[v as usize] == Some((p, Building::Settlement))
                            })
                            .map(BuildCity),
                    );
                }
                cands.extend([BuyDevCard, PlayKnight, PlayRoadBuilding]);
                if !self.played_dev_this_turn {
                    for (i, &a) in Resource::ALL.iter().enumerate() {
                        for &b in &Resource::ALL[i..] {
                            cands.push(PlayYearOfPlenty(a, b));
                        }
                        cands.push(PlayMonopoly(a));
                    }
                }
                for give in Resource::ALL {
                    for get in Resource::ALL {
                        if give != get {
                            cands.push(BankTrade { give, get });
                            cands.push(OfferTrade {
                                give: ResourceSet::single(give, 1),
                                want: ResourceSet::single(get, 1),
                            });
                        }
                    }
                }
                cands.push(EndTurn);
            }
            Phase::Discard => cands.extend(Resource::ALL.map(Discard)),
            Phase::MoveRobber => {
                for hex in 0..NUM_HEXES as HexId {
                    if hex == self.robber {
                        continue;
                    }
                    let victims = self.robbable_players(hex, p);
                    if victims.is_empty() {
                        cands.push(MoveRobber { hex, victim: None });
                    } else {
                        cands.extend(victims.into_iter().map(|v| MoveRobber {
                            hex,
                            victim: Some(v),
                        }));
                    }
                }
            }
            Phase::RoadBuilding { .. } => cands.extend((0..NUM_EDGES as EdgeId).map(BuildRoad)),
            Phase::TradeResponses => cands.extend([
                RespondToTrade { accept: true },
                RespondToTrade { accept: false },
            ]),
            Phase::TradeChoosePartner => {
                cands.extend((0..self.num_players()).map(ConfirmTrade));
                cands.push(CancelTrade);
            }
        }
        cands.retain(|a| self.check(a).is_ok());
        cands
    }
}
