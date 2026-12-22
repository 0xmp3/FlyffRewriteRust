//! Pets (test coverage plan, item 16): a system pet from its egg: summon, feeding the egg, hatching, the energy
//! that runs down and the feed that restores it, the per-minute EXP, the release penalty, and the death of the pet
//! when its energy and lives run out. Every expectation is written from retail V15's C++ (VS19 `Source`, quoted
//! below) and `pet.inc` read from the Resource by this test, never from upstream's port
//! (`flyff-game/src/item/pets/*`). The test server is the clean base: `features.sys_petleveling_mobkill` (the
//! repack's kill EXP) is off.
//!
//! Retail (`__PET_0410`, `_Common/pet.h`: `PL_EGG, PL_D, ...`, `MAX_PET_EGG_EXP 50000`, `MAX_PET_EXP 100000`):
//! - **Summon** (`CMover::ActivateSystemPet`, `MoverSkill.cpp`): the first use makes the egg (`CPet::InitEgg`: life
//!   `nDefaultLife` 1, energy `GetMaxEnergy()` = 1 for an egg, `pet.cpp:98`), `AddPetCall` to everybody around,
//!   `AddPet( pet, PF_PET )` to the owner the first time. Using the egg again releases it (`DoUseSystemPet`).
//! - **Feeding** (`CDPSrvr::OnUsePetFeed`, `DPSrvr.cpp:10054`): the whole stack is offered (`__PET_0519`); an egg takes
//!   `MAX_PET_EGG_EXP - exp` pieces at most (`SetExp( exp + n )`, `AddPetSetExp`), a pet `(max energy - energy) / 2`
//!   (`SetEnergy( energy + n * 2 )`, `AddPetFeed`); nothing to take returns silently; the stack loses `n` and the
//!   owner reads `TID_GAME_PETFEED_S01` with `n`.
//! - **Hatching** (`II_SYS_SYS_SCR_PET_HATCH`, `MoverSkill.cpp:1997`): no pet -> `TID_GAME_PET_NOT_FOUND`, not an egg ->
//!   `TID_GAME_PET_4EGG` (`nResult = 1`); else `PetLevelup` (`Mover.cpp:10956`): the kind rolled, life 1, level + 1,
//!   exp 0, energy `GetMaxEnergy()` (`pet.inc` `MaxEnergy`, D first), `AddPet( pet, PF_PET_LEVEL_UP )`.
//! - **Energy** (`ProcessPetEnergy`, `Mover.cpp:11025`): every 16 passes (`m_nCount & 15`) a pet that is not an egg loses
//!   one point (`AddPetState`); at 0 a life is spent and the energy is full again; with no life left the pet dies:
//!   life, energy, exp 0, the item `expired`, `PetRelease`.
//! - **EXP** (`ProcessPetExp`, `Mover.cpp:11112`): every 1,024 passes a pet D-A gains `pet.inc` `IncrementExp` of its
//!   level (`AddPetSetExp`), up to `MAX_PET_EXP` (no level-up by itself: higher grades come from quests, retail's
//!   `m_bEndRewardPetLevelup`).
//! - **Release** (`CMover::PetRelease`, `Mover.cpp:11177`): `pet.inc` `Penalty` of the level: `dwExp = (DWORD)( 100000 *
//!   fExp / 100.0F )` taken from the exp (never below 0), `AddPetState`, then `AddPetRelease`.
//!
//! Stand-ins, named: `/ci` (the egg, feed, hatch scrolls), `Actor::fast_forward` (passes counted one by one, as
//! retail's `m_nCount`).
//!
//! Not covered (the first six: issue #118, "Later"):
//! - the EXP stopping at `MAX_PET_EXP` (100,000 is never reached here); the dead pet's item: its `expired` flag, its
//!   EXP 0 and that it cannot be summoned again (step 8 reads the release and life 0, energy 0 only); feeding a pet at
//!   full energy (`nNum == 0` returns silently);
//! - the odds of the hatched kind (`pet.inc` weights, `pet.cpp:78`: a constant kind would pass) and hatching an egg
//!   with only part of its EXP (retail does not check it);
//! - the release of the grades C, B, A and S, of a pet with less EXP than the penalty, and of an egg (life 0 sent);
//! - the life scroll (`MoverSkill.cpp:1963`);
//! - `TID_GAME_PET_NOT_FOUND` for feeding without a pet, `TID_GAME_PET_NOWUSE` for a second pet item;
//! - summoning while flying, the owner's death (by a monster too) or teleport with a pet out;
//! - the stat bonus of the kind (`LevelupAvail` is missing from VS19's `pet.inc`), the tamer items, the feed pocket,
//!   eat pets, vis pets, the pet quests.
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^pets::/)'`.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_proto::pb;
use flyff_proto::pb::server_msg::Msg;
use ours_actor::Actor;
use ours_actor::systems::{gm, items, presets};

const PL_EGG: u32 = 0;
const PL_D: u32 = 1;
const MAX_PET_EGG_EXP: u32 = 50_000;
const PF_PET: u32 = 0;
const PF_PET_LEVEL_UP: u32 = 1;

/// `pet.inc` (UTF-16) as the test reads it: `IncrementExp` (D..A), `MaxEnergy` (D..S), `Penalty` exp (D..S).
struct PetInc {
    increment: Vec<u32>,
    max_energy: Vec<u32>,
    penalty: Vec<f32>,
}

impl PetInc {
    fn read() -> PetInc {
        let dir = std::env::var("FLYFF_RESOURCE_VS19").expect("FLYFF_RESOURCE_VS19");
        let b = std::fs::read(std::path::Path::new(&dir).join("pet.inc")).unwrap();
        assert_eq!(&b[..2], &[0xff, 0xfe], "pet.inc is UTF-16");
        let u: Vec<u16> = b[2..]
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let s = String::from_utf16_lossy(&u);
        let block = |name: &str| -> Vec<Vec<String>> {
            let start = s
                .find(&format!("\n{name}"))
                .unwrap_or_else(|| panic!("no {name}"));
            let body = &s[start..];
            let body = &body[body.find('{').unwrap() + 1..body.find('}').unwrap()];
            body.lines()
                .map(|l| {
                    l.split("//")
                        .next()
                        .unwrap()
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .filter(|w| !w.is_empty())
                .collect()
        };
        PetInc {
            increment: block("IncrementExp")
                .iter()
                .map(|w| w[0].parse().unwrap())
                .collect(),
            max_energy: block("MaxEnergy")
                .iter()
                .map(|w| w[0].parse().unwrap())
                .collect(),
            penalty: block("Penalty")
                .iter()
                .map(|w| w[0].parse().unwrap())
                .collect(),
        }
    }
}

/// The messages about the system pet the owner got since `mark`.
fn pet_msgs(a: &Actor<'_>, mark: usize) -> Vec<Msg> {
    let me = a.obj_id;
    a.log[mark..]
        .iter()
        .filter(|e| e.obj_id == 0 || e.obj_id == me)
        .filter(|e| {
            matches!(
                e.msg,
                Msg::PetCall(_)
                    | Msg::Pet(_)
                    | Msg::PetSetExp(_)
                    | Msg::PetState(_)
                    | Msg::PetFeed(_)
                    | Msg::PetReleaseNtf(_)
                    | Msg::PetLevelup(_)
            )
        })
        .map(|e| e.msg.clone())
        .collect()
}

/// The `PetState` messages since `mark`: the tick each was sent in and the energy it tells.
fn pet_states(a: &Actor<'_>, mark: usize) -> Vec<(u64, u32)> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::PetState(s) => Some((e.tick, s.energy)),
            _ => None,
        })
        .collect()
}

/// The defined texts since `mark`, `(tid, args)`.
fn texts(a: &Actor<'_>, mark: usize) -> Vec<(u32, Vec<String>)> {
    a.log[mark..]
        .iter()
        .filter_map(|e| match &e.msg {
            Msg::DefinedText(t) => Some((t.tid as u32, t.args.clone())),
            _ => None,
        })
        .collect()
}

/// Grants `n` of `item` and returns the held stack.
fn grant(a: &mut Actor<'_>, item: &str, n: u32) -> items::Held {
    must(gm::line(a, &format!("/ci {item} {n}")));
    must(a.wait_ticks(2));
    must(items::find(a, item, Some(false)))
}

/// Sends `UsePetFeed` for the stack `feed` and lets the answer arrive.
fn feed(a: &mut Actor<'_>, feed: u32) -> usize {
    let mark = a.log.len();
    must(a.send(pb::client_envelope::Msg::UsePetFeed(pb::UsePetFeed {
        feed_obj_id: feed,
    })));
    must(a.wait_ticks(3));
    mark
}

/// The count of the held stack `obj_id` (0 when gone).
fn count(a: &Actor<'_>, obj_id: u32) -> i32 {
    items::held(a)
        .iter()
        .find(|h| h.obj_id == obj_id)
        .map_or(0, |h| h.num)
}

#[test]
fn a_system_pet_from_its_egg() {
    let Some(server) = common::start_with(&[]) else {
        return;
    };
    let inc = PetInc::read();
    eprintln!(
        "pet.inc: IncrementExp {:?}, MaxEnergy {:?}, Penalty {:?}",
        inc.increment, inc.max_energy, inc.penalty
    );
    let mut a = must(Actor::spawn(&server, "Tamer"));
    must(presets::apply(&mut a, "merc30field"));
    let fed_text = must(a.define("TID_GAME_PETFEED_S01"));
    let egg_text = must(a.define("TID_GAME_PET_4EGG"));
    let mut checks = 0_u32;

    // 1. summon the egg: PetCall (level 0) and the first Pet (PF_PET): life 1, energy 1, exp 0
    let egg = grant(&mut a, "II_PET_EGG", 1);
    let mark = a.log.len();
    must(items::use_item(&mut a, egg.obj_id));
    must(a.wait_ticks(3));
    let m = pet_msgs(&a, mark);
    assert!(
        m.iter().any(
            |x| matches!(x, Msg::PetCall(c) if c.item_obj_id == egg.obj_id && c.level == PL_EGG)
        ),
        "PetCall of the egg: {m:?}"
    );
    let first = m.iter().find_map(|x| match x {
        Msg::Pet(p) => Some(p.clone()),
        _ => None,
    });
    let first = first.unwrap_or_else(|| panic!("no Pet for a new egg: {m:?}"));
    let p = first.pet.clone().unwrap();
    assert_eq!(
        (first.flag, p.level, p.exp, p.energy, p.life),
        (PF_PET, PL_EGG, 0, 1, 1),
        "InitEgg: (flag, level, exp, energy, life)"
    );
    checks += 2;

    // 2. feed the egg: a stack of 1,000 is eaten whole (exp 1,000); then stacks up to MAX_PET_EGG_EXP, the last one
    //    only in part; a full egg takes nothing (silent, the stack stays)
    let mut exp = 0_u32;
    let f = grant(&mut a, "II_SYS_SYS_FEED_01", 1000);
    let mark = feed(&mut a, f.obj_id);
    exp += 1000;
    assert!(
        pet_msgs(&a, mark)
            .iter()
            .any(|x| matches!(x, Msg::PetSetExp(e) if e.exp == exp)),
        "PetSetExp {exp}: {:?}",
        pet_msgs(&a, mark)
    );
    assert_eq!(count(&a, f.obj_id), 0, "the 1,000 feed eaten");
    assert!(
        texts(&a, mark)
            .iter()
            .any(|(t, args)| *t == fed_text && args.iter().any(|s| s.contains("1000"))),
        "TID_GAME_PETFEED_S01 1000: {:?}",
        texts(&a, mark)
    );
    checks += 3;
    let stack: u32 = 9000;
    while exp < MAX_PET_EGG_EXP {
        let f = grant(&mut a, "II_SYS_SYS_FEED_01", stack);
        let have = u32::try_from(count(&a, f.obj_id)).unwrap();
        let mark = feed(&mut a, f.obj_id);
        let eaten = have.min(MAX_PET_EGG_EXP - exp);
        exp += eaten;
        assert_eq!(
            u32::try_from(count(&a, f.obj_id)).unwrap(),
            have - eaten,
            "the stack after feeding {eaten}"
        );
        assert!(
            pet_msgs(&a, mark)
                .iter()
                .any(|x| matches!(x, Msg::PetSetExp(e) if e.exp == exp)),
            "PetSetExp {exp}: {:?}",
            pet_msgs(&a, mark)
        );
        checks += 1;
    }
    let left = items::find(&a, "II_SYS_SYS_FEED_01", Some(false)).ok();
    let left = left.expect("feed left over after the egg is full");
    let before = left.num;
    let mark = feed(&mut a, left.obj_id);
    assert_eq!(count(&a, left.obj_id), before, "a full egg eats nothing");
    assert!(
        pet_msgs(&a, mark).is_empty() && texts(&a, mark).is_empty(),
        "a full egg answers nothing"
    );
    checks += 1;

    // 3. hatch: level D, life 1, exp 0, energy MaxEnergy(D); a second hatch scroll: TID_GAME_PET_4EGG, kept
    let scroll = grant(&mut a, "II_SYS_SYS_SCR_PET_HATCH", 2);
    let mark = a.log.len();
    must(items::use_item(&mut a, scroll.obj_id));
    must(a.wait_ticks(3));
    let m = pet_msgs(&a, mark);
    let up = m
        .iter()
        .find_map(|x| match x {
            Msg::Pet(p) if p.flag == PF_PET_LEVEL_UP => p.pet.clone(),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no Pet(PF_PET_LEVEL_UP) after the hatch: {m:?}"));
    let max_d = inc.max_energy[0];
    assert_eq!(
        (up.level, up.exp, up.energy, up.life),
        (PL_D, 0, max_d, 1),
        "hatched: (level, exp, energy, life)"
    );
    assert!(up.kind < 7, "a kind of AvailDestParam: {}", up.kind);
    assert_eq!(count(&a, scroll.obj_id), 1, "one hatch scroll used");
    let mark = a.log.len();
    let _ = items::use_item(&mut a, scroll.obj_id);
    must(a.wait_ticks(3));
    assert!(
        texts(&a, mark).iter().any(|(t, _)| *t == egg_text),
        "a hatched pet: TID_GAME_PET_4EGG: {:?}",
        texts(&a, mark)
    );
    assert_eq!(count(&a, scroll.obj_id), 1, "the refused scroll is kept");
    checks += 3;
    eprintln!("hatched: kind {}, energy {max_d}", up.kind);

    // 4. energy: one point every 16 passes, each told with PetState: 161 passes hold 10 or 11 of them (11 when the
    //    first is one), 16 ticks apart
    let mark = a.log.len();
    must(a.fast_forward(16 * 10 + 1));
    let told = pet_states(&a, mark);
    assert!(
        matches!(told.len(), 10 | 11) && told.windows(2).all(|w| w[1].0 - w[0].0 == 16),
        "10 or 11 energy passes in 161, 16 ticks apart: {} (tick, energy) {told:?}",
        told.len()
    );
    assert!(
        told.windows(2).all(|w| w[1].1 + 1 == w[0].1) && told[0].1 < max_d,
        "one point a pass: {told:?}"
    );
    checks += 2;

    // 5. feed the pet: 2 energy a piece, at most (max - energy) / 2 pieces of the stack (the leftover of the egg's
    //    feeding: `/ci` adds to it). Fed right after a PetState, so the next pass is 16 ticks off and the energy is the
    //    one just told; at an odd deficit, where rounding the half up would show
    let f = grant(&mut a, "II_SYS_SYS_FEED_01", 3);
    let have = u32::try_from(count(&a, f.obj_id)).unwrap();
    let mut at = None;
    for _ in 0..2 * 16 {
        let mark = a.log.len();
        must(a.tick());
        at = pet_states(&a, mark)
            .last()
            .map(|s| s.1)
            .filter(|e| (max_d - e) % 2 == 1);
        if at.is_some() {
            break;
        }
    }
    let at = at.expect("a PetState with an odd deficit within two passes");
    let mark = feed(&mut a, f.obj_id);
    assert!(
        pet_states(&a, mark).is_empty(),
        "no energy pass around the feeding"
    );
    let fed: Vec<u32> = pet_msgs(&a, mark)
        .iter()
        .filter_map(|x| match x {
            Msg::PetFeed(p) => Some(p.energy),
            _ => None,
        })
        .collect();
    let n = have.min((max_d - at) / 2);
    let want = at + 2 * n;
    assert_eq!(
        fed,
        [want],
        "PetFeed after feeding {have} at {at} of {max_d}"
    );
    assert_eq!(
        u32::try_from(count(&a, f.obj_id)).unwrap(),
        have - n,
        "{n} pieces eaten at {at} -> {want}"
    );
    assert!(
        n > 0 && n < have,
        "the cap (max - energy) / 2 limited the feeding"
    );
    assert!(
        texts(&a, mark)
            .iter()
            .any(|(t, args)| *t == fed_text && args.iter().any(|s| *s == n.to_string())),
        "TID_GAME_PETFEED_S01 {n}"
    );
    checks += 2;

    // 6. EXP: IncrementExp(D) every 1,024 passes, from 0
    let mark = a.log.len();
    must(a.fast_forward(1024 * 2 + 1));
    let exps: Vec<u32> = pet_msgs(&a, mark)
        .iter()
        .filter_map(|x| match x {
            Msg::PetSetExp(e) => Some(e.exp),
            _ => None,
        })
        .collect();
    let step = inc.increment[0];
    // the pass counter runs since the login (`m_nCount`), not since the hatch: an earlier tick may have come
    assert!(
        exps.len() == 2 && exps[0].is_multiple_of(step) && exps[1] == exps[0] + step,
        "IncrementExp(D) {step} twice in 2,049 passes: {exps:?}"
    );
    let pet_exp = exps[1];
    checks += 1;

    // 7. release (use the egg item again): the Penalty of D off the exp, PetState, PetReleaseNtf
    // the hatch changed the item's kind in place (`m_dwItemId = pet item`), not its object id
    let pet_item = egg;
    let mark = a.log.len();
    let _ = items::use_item(&mut a, pet_item.obj_id);
    must(a.wait_ticks(3));
    let m = pet_msgs(&a, mark);
    let lost = (100_000.0_f32 * inc.penalty[0] / 100.0_f32) as u32;
    let want = pet_exp.saturating_sub(lost);
    assert!(
        m.iter()
            .any(|x| matches!(x, Msg::PetState(s) if s.exp == want)),
        "release: exp {pet_exp} - {lost} = {want}: {m:?}"
    );
    assert!(
        m.iter().any(|x| matches!(x, Msg::PetReleaseNtf(_))),
        "PetReleaseNtf: {m:?}"
    );
    checks += 2;

    // 8. summon again and let the energy run out twice: one life spent (energy full again), then the pet dies
    let mark = a.log.len();
    let _ = items::use_item(&mut a, pet_item.obj_id);
    must(a.wait_ticks(3));
    assert!(
        pet_msgs(&a, mark)
            .iter()
            .any(|x| matches!(x, Msg::PetCall(_))),
        "summoned again"
    );
    // in chunks: the actor's log is a ring, thousands of ticks overflow it
    let mut states: Vec<(u32, u32)> = Vec::new();
    let mut released = false;
    for _ in 0..(2 * max_d + 20) / 20 {
        let mark = a.log.len();
        must(a.fast_forward(16 * 20));
        for x in pet_msgs(&a, mark) {
            match x {
                Msg::PetState(s) => states.push((s.life, s.energy)),
                Msg::PetReleaseNtf(_) => released = true,
                _ => {}
            }
        }
    }
    let at = states
        .iter()
        .position(|s| *s == (0, max_d))
        .unwrap_or_else(|| {
            panic!(
                "the last life spent, energy full again: {:?}",
                &states[..8.min(states.len())]
            )
        });
    assert!(
        at > 0 && states[at - 1] == (1, 1),
        "spent from (1, 1): {:?}",
        &states[at.saturating_sub(2)..=at]
    );
    assert!(states[at + 1..].contains(&(0, 0)), "dead: life 0, energy 0");
    assert!(released, "a dead pet is released");
    checks += 3;
    assert_eq!(
        checks,
        19 + (MAX_PET_EGG_EXP - 1000).div_ceil(stack),
        "checks made"
    );
}
