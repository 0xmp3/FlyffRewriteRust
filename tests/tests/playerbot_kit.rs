//! The high-level kit of the playerbots (session 44, `Documents/Flyff/notes/high-level-gear.md`; the user's "gear by grant",
//! 2026-12-08: granted from 70, a better drop still worn). From the January 2006 data: every class's kit at 70, 86, 100 and 120 (its
//! drop-only armour, the rare weapon line of its level (Guardian .. Legendary Golden, taken from V15 by the converter), jewels,
//! +6 below 100 and +7..+10 from 100, the suit pierced); a Knight of 75 granted and wearing its
//! kit through the brain (the set bonus at +6, no second grant); a worse drop not worn, a better one worn. Needs `FLYFF_RESOURCE`
//! and `FLYFF_V6_HOME`; `-- --nocapture` prints the kits.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::ensure;
use flyff_bot::bot::assets::ItemRow;
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::gear::{self, PARTS_EARRING1, PARTS_NECKLACE1, PARTS_RING1};
use flyff_bot::playerbots::hunting::GroundUse;
use flyff_bot::playerbots::kit::{self, Piece};
use flyff_bot::playerbots::names::{Archetype, Kind, Personality, personality};
use flyff_bot::playerbots::shop::{ShopAccess, go};
use flyff_common::defs::itemkind::{IK1_WEAPON, IK3_SHIELD, IK3_SUIT};
use flyff_e2e::rig::{Rig, gm, run_test};
use flyff_sim::num::Vec3;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Runs `call` (an admin call) while the bot plays on: under lockstep the game thread ticks only with the bot.
async fn granted(
    b: &mut flyff_bot::bot::Bot,
    call: impl Future<Output = anyhow::Result<()>>,
) -> anyhow::Result<()> {
    tokio::pin!(call);
    loop {
        tokio::select! {
            r = &mut call => return r,
            r = b.run_frames(4) => { r?; }
        }
    }
}

fn person(a: Archetype, kind: Kind, sex: u32) -> Personality {
    let p = (0..4000)
        .map(personality)
        .find(|p| p.archetype == a && p.kind == kind)
        .unwrap();
    Personality { sex, ..p }
}

#[test]
fn every_class_has_a_kit_from_the_2006_data() {
    run_test(120, async {
        let rig = Rig::v6(1, 1).await?;
        let b = rig.bot(0).await?;
        let rows: Vec<&ItemRow> = b.shared.items().collect();
        let sold: Vec<u32> = rig
            .server
            .shop_table()
            .vendors
            .iter()
            .flat_map(|v| v.items.clone())
            .collect();
        let shared = Arc::clone(&b.shared);
        let name = |id: u32| shared.item(id).map_or_else(String::new, |r| r.name.clone());
        // the kit's pill (session 45): the smallest sold pill of a third of the HP, else the biggest; all four are sold
        for (hp, want) in [(3000, "Yellow Pill"), (5000, "Blue Pill"), (7700, "Red Pill"), (20_000, "Gold Pill")] {
            let got = kit::kit_heal(&rows, hp).map(name);
            ensure!(got.as_deref() == Some(want), "{hp} hp: {got:?}");
            let id = kit::kit_heal(&rows, hp).unwrap();
            ensure!(sold.contains(&id), "{want} is not sold");
        }
        for a in Archetype::ALL {
            for sex in [0, 1] {
                for level in [70u32, 86, 100, 120] {
                    let p = person(a, Kind::Casual, sex);
                    let job = a.second_job();
                    let k = kit::kit(&rows, &p, job, level, 7, kit::KIT_LEVEL);
                    let row = |pc: &Piece| b.shared.item(pc.item).unwrap();
                    let weapons: Vec<&Piece> =
                        k.pieces.iter().filter(|pc| row(pc).kind1 == IK1_WEAPON).collect();
                    let armour: Vec<&Piece> =
                        k.pieces.iter().filter(|pc| gear::is_set_part(row(pc))).collect();
                    let count = |part: u32| k.pieces.iter().filter(|pc| pc.part == part).count();
                    if sex == 0 {
                        println!(
                            "{a:?} {level}: {} | {} | rings {} earrings {} necklace {} | +{} | gold {}",
                            weapons.iter().map(|w| name(w.item)).collect::<Vec<_>>().join(", "),
                            armour.iter().map(|w| name(w.item)).collect::<Vec<_>>().join(", "),
                            k.pieces.iter().find(|pc| pc.part == PARTS_RING1).map_or_else(String::new, |pc| name(pc.item)),
                            k.pieces.iter().find(|pc| pc.part == PARTS_EARRING1).map_or_else(String::new, |pc| name(pc.item)),
                            k.pieces.iter().find(|pc| pc.part == PARTS_NECKLACE1).map_or_else(String::new, |pc| name(pc.item)),
                            k.pieces[0].upgrade,
                            k.gold,
                        );
                    }
                    let want_hands = if a == Archetype::Blade { 2 } else { 1 };
                    ensure!(weapons.len() == want_hands, "{a:?} {level}: weapons {weapons:?}");
                    // the rare line of its level (the user's decision of 2026-12-08, imported from V15 by the converter):
                    // Guardian 60, Historic 75, Angel 90, Legendary Golden 105
                    let line = match level {
                        ..75 => "Guardian",
                        75..90 => "Historic",
                        90..105 => "Angel",
                        _ => "Legendary",
                    };
                    let wname = name(weapons[0].item);
                    ensure!(wname.starts_with(line), "{a:?} {level}: {wname}, not a {line} weapon");
                    ensure!(armour.len() == 4, "{a:?} {sex} {level}: armour {armour:?}");
                    ensure!(count(PARTS_RING1) == 2 && count(PARTS_EARRING1) == 2 && count(PARTS_NECKLACE1) == 1, "{a:?} {level}: jewels");
                    // a shield for the shield builds (the user, 2026-12-08: "billposters are missing their shields")
                    let shield = k.pieces.iter().find(|pc| row(pc).kind3 == IK3_SHIELD).map(|pc| name(pc.item));
                    if sex == 0 {
                        println!("    shield: {shield:?}");
                    }
                    // the shield builds (`Archetype::shield`: Billposters, and Psykeepers since 02792db); a Knight's two-handed sword from 60
                    let wants = a.shield() && a != Archetype::Knight;
                    ensure!(shield.is_some() == wants, "{a:?} {level}: shield {shield:?}");
                    for pc in &k.pieces {
                        let r = row(pc);
                        ensure!(r.limit_level.is_none_or(|l| l <= level), "{a:?} {level}: {} needs {:?}", r.name, r.limit_level);
                        ensure!(gear::wearable(r, level, sex, job, a).is_some(), "{a:?} {sex} {level}: {} not wearable", r.name);
                    }
                    for pc in &armour {
                        ensure!(row(pc).job == Some(job), "{a:?}: {} is not its job's", name(pc.item));
                        // from 74 on the set is a drop (only the 62 set is sold)
                        if level >= 74 {
                            ensure!(!sold.contains(&pc.item), "{a:?} {level}: {} is sold", name(pc.item));
                        }
                        // from 75 the green set of its level (rarity 200, imported from V15; the user: "missing green equipment")
                        if level >= 75 {
                            ensure!(row(pc).rare == gear::RARE, "{a:?} {level}: {} is not green", name(pc.item));
                        }
                        let up = i32::from(pc.upgrade);
                        ensure!(if level < 100 { up == 6 } else { (7..=10).contains(&up) }, "{a:?} {level}: +{up}");
                    }
                    let suit = armour.iter().find(|pc| row(pc).kind3 == IK3_SUIT).unwrap();
                    ensure!(suit.piercing.len() == if level < 100 { 3 } else { 4 }, "{a:?} {level}: sockets {:?}", suit.piercing);
                    ensure!(suit.element.is_some() && weapons[0].element.is_some(), "{a:?}: no element");
                    // below the kit level: nothing
                    ensure!(kit::kit(&rows, &p, job, 69, 7, kit::KIT_LEVEL).pieces.is_empty(), "a kit at 69");
                }
            }
        }
        Ok(())
    })
    .unwrap();
}

/// A Knight of 75 with the brain and `kit_level` 70: it is granted its kit once, wears it (all four armour pieces at +6: the set
/// bonus), and then nothing is missing.
#[test]
fn a_knight_of_75_gets_and_wears_its_kit() {
    run_test(300, async {
        let rig = Rig::v6(1, 1).await?;
        let mut b = rig.bot(0).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level JOB_KNIGHT 75", 30).await?;
        gm(&mut b, "undying", 10).await?;
        let table = rig.server.hunting_table();
        let access = ShopAccess {
            addr: rig.addr(),
            token: rig.server.admin_token()?,
            table: Arc::new(rig.server.shop_table()),
        };
        let g = table
            .grounds
            .iter()
            .filter(|g| g.world == 1 && g.level.abs_diff(75) <= 3)
            .min_by_key(|g| g.level.abs_diff(75))
            .unwrap();
        let c = g.area.centre();
        ensure!(
            go(
                &mut b,
                &access,
                g.world,
                g.put_down(Vec3::new(c.x, 300.0, c.z))
            )
            .await?,
            "no teleport"
        );
        b.run_frames(60 * 3).await?;
        let p = person(Archetype::Knight, Kind::Casual, b.config().character.sex);
        let (map, claims, crowd, stats, stop) = (
            HuntingMap::default(),
            Claims::default(),
            GroundUse::default(),
            BrainStats::default(),
            AtomicBool::new(false),
        );
        let wits = Wits {
            kit_level: 70,
            fashion: false,
            party_chatter: 100,
            gate: None,
            map: &map,
            claims: &claims,
            stats: &stats,
            table: &table,
            crowd: &crowd,
            job_changes: false,
            shops: Some(&access),
            party_rules: None,
        };
        let none = |_: &Status| ();
        let t0 = std::time::Instant::now();
        while t0.elapsed() < Duration::from_secs(60) && gear::armor_set_level(&b) < 6 {
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                grind(&mut b, 0, p, &wits, &stop, &none),
            )
            .await;
        }
        // a few more rounds: no second grant
        for _ in 0..3 {
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                grind(&mut b, 0, p, &wits, &stop, &none),
            )
            .await;
        }
        let worn: Vec<String> = b
            .items()
            .equipped()
            .into_iter()
            .map(|(part, it)| {
                format!(
                    "{part}: {} +{}",
                    b.shared.item(it.item_id()).map_or("?", |r| r.name.as_str()),
                    it.elem.ability_option
                )
            })
            .collect();
        println!(
            "worn: {worn:?}; kits {}, pieces {}, gold {}",
            stats.kits.load(Ordering::Relaxed),
            stats.kit_pieces.load(Ordering::Relaxed),
            b.items().gold()
        );
        ensure!(
            gear::armor_set_level(&b) == 6,
            "the set at +{}",
            gear::armor_set_level(&b)
        );
        ensure!(
            stats.kits.load(Ordering::Relaxed) == 1,
            "kits granted: {}",
            stats.kits.load(Ordering::Relaxed)
        );
        // the pills of its HP (session 45): the bag topped up to KIT_HEALS heals that count
        let hp_max = b.fight().vitals.hp_max_seen;
        println!(
            "pills granted {}, heals that count {} (hp {hp_max})",
            stats.kit_heals.load(Ordering::Relaxed),
            gear::useful_heal_count(&b, hp_max)
        );
        ensure!(
            stats.kit_heals.load(Ordering::Relaxed) > 0
                && gear::useful_heal_count(&b, hp_max) >= kit::KIT_HEALS / 2,
            "no pills"
        );
        let w = b.items().equipped_at(gear::PARTS_RWEAPON).unwrap();
        ensure!(
            w.elem.ability_option == 6,
            "the weapon at +{}",
            w.elem.ability_option
        );
        for part in [
            PARTS_RING1,
            PARTS_RING1 + 1,
            PARTS_EARRING1,
            PARTS_EARRING1 + 1,
            PARTS_NECKLACE1,
        ] {
            ensure!(
                b.items().equipped_at(part).is_some(),
                "nothing in part {part}"
            );
        }
        ensure!(
            b.items().gold() >= 75 * 75 * 1000,
            "gold {}",
            b.items().gold()
        );
        let rows: Vec<&ItemRow> = b.shared.items().collect();
        let k = kit::kit(
            &rows,
            &p,
            Archetype::Knight.second_job(),
            75,
            u64::from(b.me().id_player),
            70,
        );
        ensure!(
            kit::missing(&b, &k, Archetype::Knight.second_job(), Archetype::Knight).is_empty(),
            "still missing"
        );
        Ok(())
    })
    .unwrap();
}

/// The "better drop" rule (the user: "if theres a better drop they take and equip it"): a Knight of 80 in its +6 kit does not put
/// on a +0 suit of a higher set (it would break the +6 bonus), but does put on a +7 one.
#[test]
fn a_better_drop_is_worn_a_worse_one_is_not() {
    run_test(300, async {
        let rig = Rig::v6(1, 1).await?;
        let mut b = rig.bot(0).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level JOB_KNIGHT 80", 30).await?;
        let (addr, token) = (rig.addr(), rig.server.admin_token()?);
        let job = Archetype::Knight.second_job();
        let sex = b.config().character.sex;
        let p = person(Archetype::Knight, Kind::Casual, sex);
        let shared = Arc::clone(&b.shared);
        let rows: Vec<&ItemRow> = shared.items().collect();
        // the kit of 70 (the set of 68), worn
        let k = kit::kit(&rows, &p, job, 70, 1, 70);
        let me = b.me().id_player;
        let name = b.me().name.clone();
        granted(
            &mut b,
            kit::grant(addr, &token, me, &name, &k.pieces, &[], 0),
        )
        .await?;
        b.run_frames(120).await?;
        let wear =
            |b: &flyff_bot::bot::Bot| gear::upgrades(b, 80, sex, job, Archetype::Knight, &[]);
        for _ in 0..4 {
            for obj in wear(&b) {
                b.equip(obj).await?;
            }
            b.run_frames(30).await?;
        }
        ensure!(
            gear::armor_set_level(&b) == 6,
            "kit of 70 at +{}",
            gear::armor_set_level(&b)
        );
        let suit_of = |l: u32| {
            rows.iter()
                .filter(|r| {
                    r.kind3 == IK3_SUIT
                        && r.job == Some(job)
                        && (r.sex == sex)
                        && r.limit_level.is_some_and(|x| x <= l)
                })
                .max_by_key(|r| r.limit_level)
                .map(|r| r.id)
                .unwrap()
        };
        let worn_suit = |b: &flyff_bot::bot::Bot| {
            b.items()
                .equipped()
                .into_iter()
                .find(|(_, it)| {
                    b.shared
                        .item(it.item_id())
                        .is_some_and(|r| r.kind3 == IK3_SUIT)
                })
                .map(|(_, it)| (it.item_id(), it.elem.ability_option))
        };
        let before = worn_suit(&b);
        let better = suit_of(80);
        ensure!(
            Some(better) != before.map(|s| s.0),
            "the set of 80 is the kit's"
        );
        // a drop of the set of 80 that defends better than the worn +6 suit but is upgraded less: it would break the +6 set bonus,
        // so it is not worn (without the set rule it would be)
        let drop = |up: u8| Piece {
            item: better,
            part: 0,
            upgrade: up,
            element: None,
            piercing: Vec::new(),
        };
        let (worn_id, worn_up) = before.unwrap();
        let worn_score = gear::score_up(shared.item(worn_id).unwrap(), worn_up, Archetype::Knight);
        let low = (0..6u8)
            .find(|u| {
                gear::score_up(
                    shared.item(better).unwrap(),
                    i32::from(*u),
                    Archetype::Knight,
                ) > worn_score
            })
            .expect("no upgrade below +6 beats the worn suit");
        println!("the set of 80 beats the worn +6 suit from +{low}");
        granted(
            &mut b,
            kit::grant(addr, &token, me, &name, &[drop(low)], &[], 0),
        )
        .await?;
        b.run_frames(120).await?;
        ensure!(wear(&b).is_empty(), "the +{low} suit would be put on");
        // a +7 one: worn
        granted(
            &mut b,
            kit::grant(addr, &token, me, &name, &[drop(7)], &[], 0),
        )
        .await?;
        b.run_frames(120).await?;
        for obj in wear(&b) {
            b.equip(obj).await?;
        }
        b.run_frames(60).await?;
        println!("suit before {before:?}, after {:?}", worn_suit(&b));
        ensure!(
            worn_suit(&b) == Some((better, 7)),
            "worn {:?}",
            worn_suit(&b)
        );
        Ok(())
    })
    .unwrap();
}

/// A Billposter of 75 with its kit and a cheer stick: its cheers put the two-handed stick on (the shield comes off), and after
/// them the knuckle and the shield go back on (the user, 2026-12-08: "billposters are missing their shields").
#[test]
fn a_billposter_keeps_its_shield_through_its_cheers() {
    run_test(300, async {
        let rig = Rig::v6(1, 1).await?;
        let mut b = rig.bot(0).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level JOB_BILLPOSTER 75", 30).await?;
        gm(&mut b, "undying", 10).await?;
        // a cheer stick for its cheers, as the job change gives one
        gm(&mut b, "createitem 10258 1", 20).await?;
        let table = rig.server.hunting_table();
        let access = ShopAccess {
            addr: rig.addr(),
            token: rig.server.admin_token()?,
            table: Arc::new(rig.server.shop_table()),
        };
        let g = table
            .grounds
            .iter()
            .filter(|g| g.world == 1 && g.level.abs_diff(75) <= 3)
            .min_by_key(|g| g.level.abs_diff(75))
            .unwrap();
        let c = g.area.centre();
        ensure!(
            go(
                &mut b,
                &access,
                g.world,
                g.put_down(Vec3::new(c.x, 300.0, c.z))
            )
            .await?,
            "no teleport"
        );
        b.run_frames(60 * 3).await?;
        let p = person(
            Archetype::Billposter,
            Kind::Casual,
            b.config().character.sex,
        );
        let (map, claims, crowd, stats, stop) = (
            HuntingMap::default(),
            Claims::default(),
            GroundUse::default(),
            BrainStats::default(),
            AtomicBool::new(false),
        );
        let wits = Wits {
            kit_level: 70,
            fashion: false,
            party_chatter: 100,
            gate: None,
            map: &map,
            claims: &claims,
            stats: &stats,
            table: &table,
            crowd: &crowd,
            job_changes: false,
            shops: Some(&access),
            party_rules: None,
        };
        let none = |_: &Status| ();
        let t0 = std::time::Instant::now();
        while t0.elapsed() < Duration::from_secs(90)
            && !(stats.buffs_cast.load(Ordering::Relaxed) >= 2
                && stats.kills.load(Ordering::Relaxed) >= 2)
        {
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                grind(&mut b, 0, p, &wits, &stop, &none),
            )
            .await;
        }
        // the timeout above can cancel the brain in the middle of its cheers (the stick in hand): the next fight puts the
        // fighting weapon and the shield back (`fight`, "a stick still in hand from an earlier swap"), so it gets a few more
        // rounds until it has (session 45: pills and cooldown waits shifted the timing, and 1 run in 3 ended mid-cheer)
        let stick_in_hand = |b: &flyff_bot::bot::Bot| {
            b.items()
                .equipped_at(gear::PARTS_RWEAPON)
                .and_then(|it| b.shared.item(it.item_id()))
                .is_some_and(|r| r.name.contains("Stick"))
        };
        for _ in 0..6 {
            if !stick_in_hand(&b) {
                break;
            }
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                grind(&mut b, 0, p, &wits, &stop, &none),
            )
            .await;
        }
        let shield = b
            .items()
            .equipped_at(gear::PARTS_SHIELD)
            .and_then(|it| b.shared.item(it.item_id()))
            .map(|r| r.name.clone());
        let hand = b
            .items()
            .equipped_at(gear::PARTS_RWEAPON)
            .and_then(|it| b.shared.item(it.item_id()))
            .map(|r| r.name.clone());
        println!(
            "buffs cast {}, kills {}; in hand {hand:?}, shield {shield:?}",
            stats.buffs_cast.load(Ordering::Relaxed),
            stats.kills.load(Ordering::Relaxed)
        );
        ensure!(
            stats.buffs_cast.load(Ordering::Relaxed) >= 1,
            "no cheers cast"
        );
        ensure!(
            shield.is_some(),
            "no shield after the cheers (in hand {hand:?})"
        );
        ensure!(
            hand.as_deref().is_some_and(|n| !n.contains("Stick")),
            "the stick is still in hand: {hand:?}"
        );
        Ok(())
    })
    .unwrap();
}

/// Fashion (session 45, `Documents/Flyff/notes/bot-fashion.md`): a bot of 100 with `bots.fashion` is granted the look its seed
/// draws ([`flyff_bot::playerbots::fashion::look`], this month: Santa or Rudolf for half of the wearers in December) and wears
/// every piece in its costume slot or mask slot, over the armour; one grant only.
#[test]
fn a_bot_of_100_wears_its_fashion() {
    use flyff_bot::playerbots::fashion;
    run_test(240, async {
        let rig = Rig::v6(1, 1).await?;
        let mut b = rig.bot(0).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level JOB_KNIGHT 100", 30).await?;
        gm(&mut b, "undying", 10).await?;
        let table = rig.server.hunting_table();
        let access = ShopAccess {
            addr: rig.addr(),
            token: rig.server.admin_token()?,
            table: Arc::new(rig.server.shop_table()),
        };
        let p = person(Archetype::Knight, Kind::Pro, b.config().character.sex);
        let look = fashion::look(
            u64::from(b.me().id_player),
            b.config().character.sex,
            100,
            Kind::Pro,
            fashion::month_now(),
            &|id| b.shared.item(id).is_some(),
        );
        let shared = Arc::clone(&b.shared);
        let name = |id: u32| shared.item(id).map_or_else(String::new, |r| r.name.clone());
        println!(
            "player {} look: {:?}",
            b.me().id_player,
            look.iter().map(|&i| name(i)).collect::<Vec<_>>()
        );
        ensure!(
            !look.is_empty(),
            "this bot's seed draws no fashion: pick another level or kind"
        );
        let (map, claims, crowd, stats, stop) = (
            HuntingMap::default(),
            Claims::default(),
            GroundUse::default(),
            BrainStats::default(),
            AtomicBool::new(false),
        );
        let wits = Wits {
            kit_level: 0,
            fashion: true,
            party_chatter: 100,
            gate: None,
            map: &map,
            claims: &claims,
            stats: &stats,
            table: &table,
            crowd: &crowd,
            job_changes: false,
            shops: Some(&access),
            party_rules: None,
        };
        let none = |_: &Status| ();
        let worn = |b: &flyff_bot::bot::Bot, id: u32| {
            b.shared
                .item(id)
                .and_then(|r| r.parts)
                .and_then(|part| b.items().equipped_at(part))
                .is_some_and(|it| it.item_id() == id)
        };
        let t0 = std::time::Instant::now();
        while t0.elapsed() < Duration::from_secs(90) && !look.iter().all(|&i| worn(&b, i)) {
            let _ = tokio::time::timeout(
                Duration::from_secs(5),
                grind(&mut b, 0, p, &wits, &stop, &none),
            )
            .await;
        }
        let shown: Vec<String> = b
            .items()
            .equipped()
            .into_iter()
            .map(|(part, it)| format!("{part}: {}", name(it.item_id())))
            .collect();
        println!(
            "worn: {shown:?}; granted {}, put on {}",
            stats.fashion_pieces.load(Ordering::Relaxed),
            stats.fashion_worn.load(Ordering::Relaxed)
        );
        for &id in &look {
            ensure!(worn(&b, id), "{} not worn", name(id));
        }
        ensure!(
            stats.fashion_pieces.load(Ordering::Relaxed) == look.len() as u64,
            "granted {} for a look of {}",
            stats.fashion_pieces.load(Ordering::Relaxed),
            look.len()
        );
        Ok(())
    })
    .unwrap();
}

/// Food and pills have their own cooldowns (2.5 s and 10 s, `CooltimeMgr` groups 1 and 2; session 45): the bot's mirror of them
/// matches the server's (a pill used again at once is refused: the stack stays; after the wait it is taken), and its heal choice
/// takes the food while the pill waits.
#[test]
fn heals_follow_the_food_and_pill_cooldowns() {
    const BLUE_PILL: u32 = 2894;
    const STAR_CANDY: u32 = 2830;
    run_test(120, async {
        let rig = Rig::v6(1, 1).await?;
        let mut b = rig.bot(0).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level JOB_KNIGHT 75", 30).await?;
        let (addr, token) = (rig.addr(), rig.server.admin_token()?);
        let (me, name) = (b.me().id_player, b.me().name.clone());
        granted(
            &mut b,
            kit::grant(
                addr,
                &token,
                me,
                &name,
                &[],
                &[(BLUE_PILL, 3), (STAR_CANDY, 3)],
                0,
            ),
        )
        .await?;
        b.run_frames(30).await?;
        let count = |b: &flyff_bot::bot::Bot, id: u32| b.items().count_of(id);
        let obj = |b: &flyff_bot::bot::Bot, id: u32| b.items().find(id).unwrap().obj_id();
        ensure!(
            count(&b, BLUE_PILL) == 3 && count(&b, STAR_CANDY) == 3,
            "not granted"
        );
        b.use_item(obj(&b, BLUE_PILL)).await?;
        ensure!(count(&b, BLUE_PILL) == 2, "the first pill was not taken");
        ensure!(
            !b.item_ready(BLUE_PILL) && b.item_ready(STAR_CANDY),
            "the bot's cooldowns"
        );
        // the choice for a big wound: the candy, the pill waits
        let pick = gear::heal_for(&b, 5000).and_then(|o| b.items().get(o).map(|i| i.item_id()));
        ensure!(pick == Some(STAR_CANDY), "picked {pick:?}");
        // the server agrees: a pill again at once is refused
        b.use_item(obj(&b, BLUE_PILL)).await?;
        ensure!(
            count(&b, BLUE_PILL) == 2,
            "the server took a pill within its cooldown"
        );
        let wait = b.item_wait(BLUE_PILL);
        println!("pill ready in {wait} frames");
        b.run_frames(wait + 10).await?;
        b.use_item(obj(&b, BLUE_PILL)).await?;
        ensure!(
            count(&b, BLUE_PILL) == 1,
            "the pill was refused after its cooldown"
        );
        Ok(())
    })
    .unwrap();
}
