//! One online bot, brain and body connected: the brains that the host gives its bots (#165).
//!
//! What all brains share, the hunting grounds and the maps, takes about two seconds to make. [`Hunters::make`] does that
//! once, on a thread of its own: neither the game nor the threads that step the bots wait for it. A bot that comes in
//! before it is done stands still until then. (The host lets nobody in before, as the bots' homes are on those grounds.)

use super::{Brains, TARGET};
use crate::brain::{Hunter, Shared};
use crate::roster::{Bot, bands};
use crate::types::{Actions, Brain, Identity, Place, View};
use crate::world::grounds::{Grounds, SpawnRates};
use crate::world::path::Maps;
use crate::world::shops::{Placed, Shops};
use flyff_assets::build::collision::CollisionSet;
use flyff_common::CharacterId;
use flyff_data::GameData;
use flyff_sim::anim::motion_table::MotionTable;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

/// Makes the brains of one server's bots. All of them share one [`Shared`]. Cheap to clone.
#[derive(Clone, Default)]
pub struct Hunters {
    /// Empty until it is made.
    shared: Arc<OnceLock<Arc<Shared>>>,
}

impl Hunters {
    /// For a server with this data, these collision maps and animations (`ServerDerived::collision`, `motions`) and spawns.
    /// Returns at once.
    pub fn make(
        data: Arc<GameData>,
        collision: Option<Arc<CollisionSet>>,
        motions: Option<Arc<MotionTable>>,
        rates: SpawnRates,
    ) -> std::io::Result<Self> {
        Self::make_with_shops(data, collision, motions, rates, Vec::new())
    }

    /// [`Hunters::make`] with the townspeople of the worlds: the bots go to those who keep a shop.
    pub fn make_with_shops(
        data: Arc<GameData>,
        collision: Option<Arc<CollisionSet>>,
        motions: Option<Arc<MotionTable>>,
        rates: SpawnRates,
        placed: Vec<Placed>,
    ) -> std::io::Result<Self> {
        Self::make_with(move || {
            let maps = Maps::new(collision, &data);
            let grounds = Grounds::build(&data, &maps, rates);
            let shops = Shops::build(&data, &maps, &placed);
            let shared = Shared::new(data, maps, grounds);
            shared.with_motions(motions).with_shops(shops)
        })
    }

    /// [`Hunters::make`] with something else to share, for tests.
    pub fn make_with(make: impl FnOnce() -> Shared + Send + 'static) -> std::io::Result<Self> {
        let hunters = Self::default();
        let shared = Arc::clone(&hunters.shared);
        std::thread::Builder::new()
            .name("ours-bots-grounds".to_owned())
            .spawn(move || {
                let t = Instant::now();
                let Ok(made) = catch_unwind(AssertUnwindSafe(make)) else {
                    tracing::error!(target: TARGET, "the hunting grounds could not be made: no playerbot comes");
                    return;
                };
                tracing::info!(
                    target: TARGET,
                    "{} hunting grounds in {} ms",
                    made.grounds.list().len(),
                    t.elapsed().as_millis()
                );
                let _ = shared.set(Arc::new(made));
            })?;
        Ok(hunters)
    }

    /// What the brains share, once it is made.
    pub fn shared(&self) -> Option<&Arc<Shared>> {
        self.shared.get()
    }

    /// The brain for one login of `bot`.
    pub fn brain(&self, bot: &Bot) -> Hunting {
        Hunting {
            hunters: self.clone(),
            who: bot.identity.clone(),
            character: bot.character,
            home: bot.place,
            hunter: None,
        }
    }

    /// As the host takes them, with the grounds for the bots' homes.
    pub fn brains(self) -> Brains {
        let hunters = self.clone();
        Brains {
            new: Arc::new(move |bot| Box::new(self.brain(bot))),
            shared: Some(Arc::new(move || hunters.shared().cloned())),
        }
    }
}

/// A [`Hunter`] as soon as there are hunting grounds; until then a bot that stands still.
pub struct Hunting {
    hunters: Hunters,
    who: Identity,
    character: CharacterId,
    /// The entry of its home ground, if it has one.
    home: Place,
    hunter: Option<Hunter>,
}

impl Hunting {
    /// The hunter, since there are grounds.
    pub fn hunter(&self) -> Option<&Hunter> {
        self.hunter.as_ref()
    }
}

impl Brain for Hunting {
    fn step(&mut self, view: &View) -> Actions {
        if self.hunter.is_none() {
            let shared = self.hunters.shared().cloned();
            self.hunter = shared.map(|s| {
                let home = bands::ground_at(&s.grounds, self.home, view.me.level);
                let hunter = Hunter::new(s, &self.who, self.character);
                match home {
                    Some(ground) => hunter.at_home(ground),
                    None => hunter,
                }
            });
        }
        self.hunter
            .as_mut()
            .map_or_else(Actions::none, |h| h.step(view))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::roster::levels::Start;
    use crate::types::{BotIndex, Class, Personality, Place};
    use flyff_common::{AccountId, WorldId};
    use std::time::Duration;

    pub fn bot(i: u32) -> Bot {
        Bot {
            identity: Identity {
                index: BotIndex(i),
                name: String::new(),
                sex: 0,
                personality: Personality::Casual,
                class: Class::Blade,
            },
            account: AccountId(i),
            character: CharacterId(i),
            start: Start {
                level: 1,
                job: 0,
                penya: 0,
                gear: Vec::new(),
                kit: Vec::new(),
            },
            new: false,
            place: Place {
                world: WorldId(1),
                x: 0.0,
                z: 0.0,
            },
            level: 1,
            job: 0,
        }
    }

    /// Whoever asks for a brain, or is asked by one, never waits for the grounds. They are made once, for all.
    #[test]
    fn a_bot_that_comes_before_the_grounds_stands_still_until_they_are_there() {
        let (go, wait) = flume::bounded::<()>(1);
        let hunters = Hunters::make_with(move || {
            wait.recv().unwrap();
            Shared::new(Arc::default(), Maps::default(), Grounds::default())
        })
        .unwrap();
        let mut brains = [1, 2].map(|i| hunters.brain(&bot(i)));
        let view = crate::brain::tests::view(100, &[]);
        for b in &mut brains {
            assert_eq!(b.step(&view), Actions::none());
            assert!(b.hunter().is_none());
        }
        go.send(()).unwrap();
        let t = Instant::now();
        while hunters.shared().is_none() {
            assert!(t.elapsed() < Duration::from_secs(10), "never made");
            std::thread::sleep(Duration::from_millis(1));
        }
        for b in &mut brains {
            b.step(&view);
            assert!(b.hunter().is_some());
        }
        // the hunters and this test
        assert_eq!(Arc::strong_count(hunters.shared().unwrap()), 3);
    }
}
