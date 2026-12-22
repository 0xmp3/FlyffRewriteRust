//! The body: one bot as a player inside the server. It joins, keeps the view of what the bot sees, and sends its
//! actions. It decides nothing and never blocks (#160).

pub mod act;
pub mod join;
pub mod view;
