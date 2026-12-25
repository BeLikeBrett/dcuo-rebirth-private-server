//! The server, being moved here from the Python in `server/` piece by piece. Each piece has to give the same answers.
//!
//! link: one player's connection. host: everybody's connections, and the way to the rules of the game.
pub mod host;
pub mod link;
