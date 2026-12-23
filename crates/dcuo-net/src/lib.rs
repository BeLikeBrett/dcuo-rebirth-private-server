//! The UDP protocol DC Universe Online speaks (protocol version 3, no CRC, no transport encryption).
//!
//! * [`wire`]: packets, length prefixes, multi packets and message groups
//! * [`stream`]: puts one direction's reliable packets back in order and joins fragments
//! * [`cipher`]: message encryption, with the key read from the player's own game file
//! * [`probe`]: asks a server whether it is up
//! * [`spawn`]: sees whether a world message describes another player
pub mod cipher;
pub mod probe;
pub mod spawn;
pub mod stream;
pub mod wire;
