//! Recording the official game: used by the app and by `dcuo-record`, the recorder for a terminal.
//!
//! capture: gets the game's network traffic. clean: turns it into a file that is safe to share. live: what is in it
//! while it is still going on. session: one recording from start to finish.
pub mod capfile;
pub mod capture;
pub mod clean;
pub mod live;
pub mod locate;
pub mod session;
