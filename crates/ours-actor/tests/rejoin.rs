//! Re-joining: a name an earlier actor used on this home joins as that character again (saved level, gold), and a
//! player's character of that name is never taken. VS19 data; run with BOTH `FLYFF_RESOURCE_VS19` and
//! `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::{must, start};
use ours_actor::Actor;
use ours_actor::systems::presets;
use ours_testbot::Bot;

#[test]
fn an_actor_comes_back_as_itself() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActBack"));
    assert!(!a.rejoined, "a new name is a new character");
    let character = a.character;
    must(presets::apply(&mut a, "vagrant15"));
    let (level, gold) = (must(a.detail()).level, must(a.inventory()).gold);
    assert!(level > 1, "the preset did not level: {level}");
    must(a.leave());
    drop(a);

    // the same name, another case: the same character, as saved
    let mut b = must(Actor::spawn(&server, "actback"));
    assert!(b.rejoined, "not re-joined");
    assert_eq!(b.character, character);
    assert_eq!(b.name, "ActBack", "the saved name");
    assert_eq!(must(b.detail()).level, level);
    assert_eq!(must(b.inventory()).gold, gold);
    assert_ne!(b.obj_id, 0, "not in the world");
    eprintln!(
        "re-joined {} #{}: level {level}, gold {gold}",
        b.name, b.obj_id
    );
}

/// A second spawn of a name whose actor is online is refused (`AlreadyOnline`), and the actor that is there stays.
#[test]
fn a_second_spawn_never_kicks_the_actor_online() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActTwice"));
    let e = Actor::spawn(&server, "ActTwice")
        .err()
        .expect("joined twice");
    assert!(e.why.contains("refused"), "{e}");
    // still in the world: it can act, and its session is open
    must(a.wait_ticks(5));
    must(ours_actor::systems::chat::say(&mut a, "still here"));
}

#[test]
fn a_players_character_is_never_taken() {
    let Some(server) = start() else { return };
    let mut bot = Bot::connect(&server, "realplayer").unwrap();
    bot.create_character(&server, 0, "Realone").unwrap();
    let e = Actor::spawn(&server, "Realone")
        .err()
        .expect("took a player's character");
    assert!(e.why.contains("belongs to a player"), "{e}");
}
