//! Everything a player can do, and everything the engine reports back.

use crate::resources::{Resource, ResourceSet};
use crate::topology::{EdgeId, HexId, VertexId};

pub type PlayerId = u8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DevCard {
    Knight = 0,
    RoadBuilding = 1,
    YearOfPlenty = 2,
    Monopoly = 3,
    VictoryPoint = 4,
}

impl DevCard {
    pub const ALL: [DevCard; 5] = [
        DevCard::Knight,
        DevCard::RoadBuilding,
        DevCard::YearOfPlenty,
        DevCard::Monopoly,
        DevCard::VictoryPoint,
    ];
    /// Copies of each card in a fresh deck.
    pub const DECK: [(DevCard, u8); 5] = [
        (DevCard::Knight, 14),
        (DevCard::RoadBuilding, 2),
        (DevCard::YearOfPlenty, 2),
        (DevCard::Monopoly, 2),
        (DevCard::VictoryPoint, 5),
    ];

    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Building {
    Settlement,
    City,
}

/// An action taken by the player whose decision it currently is (see `GameState::actor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Free during setup, otherwise costs brick, lumber, wool, grain.
    BuildSettlement(VertexId),
    BuildCity(VertexId),
    /// Free during setup and Road Building, otherwise costs brick and lumber.
    BuildRoad(EdgeId),
    RollDice,
    BuyDevCard,
    PlayKnight,
    PlayRoadBuilding,
    PlayYearOfPlenty(Resource, Resource),
    PlayMonopoly(Resource),
    /// Discard one card after a 7; repeated until the required number is gone.
    Discard(Resource),
    /// Move the robber and steal from `victim` (None only when nobody there can be robbed).
    MoveRobber {
        hex: HexId,
        victim: Option<PlayerId>,
    },
    /// Trade with the bank at the best ratio this player has (4:1, 3:1 or 2:1).
    BankTrade {
        give: Resource,
        get: Resource,
    },
    /// Offer a trade to every other player.
    OfferTrade {
        give: ResourceSet,
        want: ResourceSet,
    },
    /// Another player's answer to the open offer.
    RespondToTrade {
        accept: bool,
    },
    /// The offering player completes the trade with one player who accepted.
    ConfirmTrade(PlayerId),
    CancelTrade,
    EndTurn,
}

/// What happened, in order. Some events carry private information
/// (`Stole::resource`, `BoughtDevCard::card`); `view` strips them per player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Rolled {
        player: PlayerId,
        dice: (u8, u8),
    },
    Produced {
        player: PlayerId,
        resources: ResourceSet,
    },
    Built {
        player: PlayerId,
        building: Building,
        vertex: VertexId,
    },
    BuiltRoad {
        player: PlayerId,
        edge: EdgeId,
    },
    /// `card` is None in views of other players: the purchase is public, the card is not.
    BoughtDevCard {
        player: PlayerId,
        card: Option<DevCard>,
    },
    PlayedDevCard {
        player: PlayerId,
        card: DevCard,
    },
    YearOfPlenty {
        player: PlayerId,
        resources: ResourceSet,
    },
    Monopoly {
        player: PlayerId,
        resource: Resource,
        taken: u8,
    },
    Discarded {
        player: PlayerId,
        resource: Resource,
    },
    RobberMoved {
        player: PlayerId,
        hex: HexId,
    },
    /// `resource` is None in views of players other than the thief and victim.
    Stole {
        thief: PlayerId,
        victim: PlayerId,
        resource: Option<Resource>,
    },
    BankTraded {
        player: PlayerId,
        gave: ResourceSet,
        got: Resource,
    },
    TradeOffered {
        player: PlayerId,
        give: ResourceSet,
        want: ResourceSet,
    },
    TradeResponse {
        player: PlayerId,
        accept: bool,
    },
    Traded {
        offerer: PlayerId,
        partner: PlayerId,
        gave: ResourceSet,
        got: ResourceSet,
    },
    TradeCancelled {
        player: PlayerId,
    },
    LongestRoadChanged {
        holder: Option<PlayerId>,
        length: u8,
    },
    LargestArmyChanged {
        holder: PlayerId,
        knights: u8,
    },
    TurnEnded {
        player: PlayerId,
    },
    /// A player's exact count of one resource became public knowledge. The
    /// engine never emits this; importers of other engines' logs do (for
    /// example after a monopoly whose take is not recorded, the count follows
    /// from the bank).
    ResourceCountKnown {
        player: PlayerId,
        resource: Resource,
        count: u8,
    },
    GameWon {
        player: PlayerId,
        points: u8,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleError {
    WrongPhase,
    CannotAfford,
    NoPiecesLeft,
    Occupied,
    TooCloseToBuilding,
    NotConnected,
    NotYourSettlement,
    DevCardUnavailable,
    AlreadyPlayedDevCard,
    DeckEmpty,
    BankEmpty,
    NoCardToDiscard,
    RobberMustMove,
    InvalidVictim,
    InvalidTrade,
    TradeLimitReached,
    GameOver,
}

impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for RuleError {}
