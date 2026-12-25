//! A page for trying the generation crates one at a time or as a pipeline: words, pictures,
//! vectors, clips, sound and cards. A development tool with no sign-in; it listens on this machine
//! only unless told otherwise.

pub mod board;
mod card;
pub mod engines;
mod film;
pub mod library;
pub mod pipeline;
pub mod routes;
pub mod runs;
mod sample;
mod sounds;
mod steps;
mod title;
