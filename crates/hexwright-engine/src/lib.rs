//! Hexwright engine: a deterministic rules engine for a 4-player hex-settlement
//! trading game (the base rules of the well-known board game, with original naming).
//!
//! ```
//! use hexwright_engine::{Config, GameState};
//! let mut game = GameState::new(Config::default(), 42);
//! while !game.is_over() && game.turn < 5 {
//!     let action = game.legal_actions()[0];
//!     game.apply(action).unwrap();
//! }
//! ```

pub mod action;
pub mod board;
pub mod resources;
pub mod rng;
mod rules;
pub mod state;
pub mod topology;
pub mod view;

pub use action::{Action, Building, DevCard, Event, PlayerId, RuleError};
pub use board::{Board, Harbor, Terrain};
pub use resources::{Resource, ResourceSet};
pub use rng::Rng;
pub use state::{Config, GameState, Phase, PlayerState, TradeOffer};
pub use topology::{topology, EdgeId, HexId, VertexId};
pub use view::{HiddenGuess, PlayerView, PublicTurnState};
