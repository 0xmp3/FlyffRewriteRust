//! Which bots are online: those near a real player (#164).
//!
//! Out of everybody's sight a bot is logged out and costs nothing. The idea is that of our own old bots.

use crate::types::Place;

/// A bot stays while somebody is within this many times the radius that brings it in: so one at the edge does not come
/// and go with every step of the player.
const STAY: f32 = 1.5;

/// Who is online.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    /// Metres from a real player to a bot's place that bring the bot in; 0: every bot is always online.
    pub radius: f32,
    /// Ticks a bot stays when nobody is near any more.
    pub stay: u64,
    /// No more bots than this are online at once; 0: no limit.
    pub most: u32,
}

/// One bot when not all can be online ([`Rules::most`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wish {
    /// Its gate is open.
    pub open: bool,
    /// It is online already.
    pub online: bool,
    /// Metres to the nearest real player.
    pub metres: f32,
}

/// Which of the bots may be online, at most [`Rules::most`]: first those that are and still have somebody near, then those that
/// come in, the nearest first, and last those that only stay a while longer. So a player on the way always has bots around, and
/// two bots equally far away do not take turns.
pub fn admit(rules: Rules, wishes: &[Wish]) -> Vec<bool> {
    let mut may: Vec<bool> = wishes.iter().map(|w| w.open).collect();
    let most = usize::try_from(rules.most).unwrap_or(usize::MAX);
    if most == 0 {
        return may;
    }
    let mut order: Vec<(usize, &Wish)> =
        wishes.iter().enumerate().filter(|(_, w)| w.open).collect();
    let rank = |w: &Wish| match (
        w.online,
        rules.radius <= 0.0 || w.metres <= rules.radius * STAY,
    ) {
        (true, true) => 0,
        (false, _) => 1,
        (true, false) => 2,
    };
    order.sort_by(|(_, a), (_, b)| rank(a).cmp(&rank(b)).then(a.metres.total_cmp(&b.metres)));
    for (i, _) in order.into_iter().skip(most) {
        if let Some(may) = may.get_mut(i) {
            *may = false;
        }
    }
    may
}

/// Metres from `place` to the nearest of the players.
pub fn nearest(place: Place, players: &[Place]) -> f32 {
    players
        .iter()
        .filter_map(|p| p.distance(place))
        .fold(f32::INFINITY, f32::min)
}

/// Whether one bot should be online.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gate {
    open: bool,
    /// The last tick somebody was near.
    near: Option<u64>,
}

impl Gate {
    /// Looks at where the real players are: should the bot, whose place this is, be online now?
    pub fn look(&mut self, rules: Rules, place: Place, players: &[Place], now: u64) -> bool {
        if rules.radius <= 0.0 {
            self.open = true;
            return true;
        }
        let nearest = nearest(place, players);
        if nearest <= rules.radius * STAY {
            self.near = Some(now);
        }
        self.open = nearest <= rules.radius
            || (self.open
                && self
                    .near
                    .is_some_and(|t| now.saturating_sub(t) < rules.stay));
        self.open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flyff_common::WorldId;

    const RULES: Rules = Rules {
        radius: 100.0,
        stay: 900,
        most: 0,
    };

    fn at(x: f32) -> Place {
        Place {
            world: WorldId(1),
            x,
            z: 0.0,
        }
    }

    #[test]
    fn a_player_near_by_brings_it_in() {
        let look = |players: &[Place]| Gate::default().look(RULES, at(0.0), players, 5);
        assert!(!look(&[]));
        assert!(look(&[at(100.0)]));
        // near enough to stay, not to come in
        assert!(!look(&[at(101.0)]));
        // the nearest counts, whatever the order
        assert!(look(&[at(5000.0), at(50.0), at(3000.0)]));
        let elsewhere = Place {
            world: WorldId(2),
            ..at(0.0)
        };
        assert!(!look(&[elsewhere]));
    }

    #[test]
    fn it_stays_a_while_after_the_last_one_left() {
        let mut g = Gate::default();
        assert!(g.look(RULES, at(0.0), &[at(10.0)], 1000));
        // at the edge the time does not begin
        assert!(g.look(RULES, at(0.0), &[at(149.0)], 5000));
        assert!(g.look(RULES, at(0.0), &[at(151.0)], 5899));
        // back in time: it begins anew
        assert!(g.look(RULES, at(0.0), &[at(149.0)], 5899));
        assert!(g.look(RULES, at(0.0), &[], 6798));
        assert!(!g.look(RULES, at(0.0), &[], 6799));
        // out is out until somebody comes near again
        assert!(!g.look(RULES, at(0.0), &[at(149.0)], 6800));
        assert!(g.look(RULES, at(0.0), &[at(99.0)], 6801));
    }

    #[test]
    fn without_a_radius_it_is_always_online() {
        let rules = Rules {
            radius: 0.0,
            ..RULES
        };
        assert!(Gate::default().look(rules, at(0.0), &[], 0));
    }

    #[test]
    fn no_more_than_the_limit_and_the_nearest_first() {
        let wish = |online, metres| Wish {
            open: true,
            online,
            metres,
        };
        let shut = Wish {
            open: false,
            online: true,
            metres: 1.0,
        };
        let all = [
            wish(false, 30.0),
            wish(true, 90.0),
            shut,
            wish(true, 200.0),
            wish(false, 10.0),
            wish(true, 50.0),
        ];
        let may = |most| {
            let may = admit(Rules { most, ..RULES }, &all);
            (0..all.len()).filter(|i| may[*i]).collect::<Vec<_>>()
        };
        assert_eq!(may(0), [0, 1, 3, 4, 5]);
        assert_eq!(may(9), [0, 1, 3, 4, 5]);
        // the one that nobody is near any more goes first, then those that are not in yet
        assert_eq!(may(4), [0, 1, 4, 5]);
        assert_eq!(may(3), [1, 4, 5]);
        assert_eq!(may(2), [1, 5]);
        assert_eq!(may(1), [5]);
        // always online: whoever is in stays in
        let rules = Rules {
            radius: 0.0,
            most: 1,
            ..RULES
        };
        let far = f32::INFINITY;
        assert_eq!(
            admit(rules, &[wish(false, far), wish(true, far)]),
            [false, true]
        );
    }
}
