//! The server, being moved here from the Python in `server/` piece by piece. Each piece has to give the same answers.
//!
//! link: one player's connection. host: everybody's connections, and the way to the rules of the game.
//! codec: how the game writes numbers and blocks. interest: things in the world and changes to them.
//! part: what those things are made of. version: the differences between the game's updates.
pub mod codec;
pub mod host;
pub mod interest;
pub mod link;
pub mod part;
pub mod version;
