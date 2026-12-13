//! The headless client: an account, a character, into the world, the way the web client does it.

#![allow(clippy::unwrap_used, clippy::print_stderr)]

use ours_testbot::Bot;
use ours_testkit::{TestServer, TestServerOptions, require_resource};

#[test]
fn logs_in_creates_a_character_and_enters_the_world() {
    let resource = require_resource!();
    let server = TestServer::start(TestServerOptions {
        resource: Some(resource),
        ..Default::default()
    })
    .unwrap();

    let mut bot = Bot::connect(&server, "ourbot1").unwrap();
    assert_eq!(bot.hello_ack.as_ref().unwrap().account, "ourbot1");
    assert!(
        bot.char_list.as_ref().unwrap().slots.is_empty(),
        "a new account has no characters"
    );

    let slot = bot.create_character(&server, 0, "Ourbotone").unwrap();
    assert_eq!(slot.level, 1);
    assert_eq!(slot.job, 0, "a new character is a vagrant");

    bot.enter_world(&server, &slot).unwrap();
    let (obj_id, me) = bot.spawn_self.clone().unwrap();
    assert_ne!(obj_id, 0);
    let pos = me.obj.as_ref().and_then(|o| o.pos.as_ref()).unwrap();
    eprintln!(
        "in world: obj {obj_id} at ({:.0}, {:.0}, {:.0}), {} messages, server frame {}",
        pos.x,
        pos.y,
        pos.z,
        bot.received.len(),
        bot.server_frame
    );
    assert!(bot.closed().is_none());
    assert_eq!(server.shutdown(), 0);
}
