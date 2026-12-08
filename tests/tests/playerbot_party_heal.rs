//! A party's Ringmaster is pure support (session 46, the user's play tests of 2026-12-08: "they dont heal, theyre on point with
//! buffs", then "rms attack and dont heal you" and buffs only 20-30 s after the join; the user's call: "in a party they resort
//! to there main role, which is pure support"). A level-60 Blade "player" (bot 0, scripted, `undying2`: hurt but never dead; no armour) is hurt below
//! 60 % before it invites a level-62 Ringmaster playerbot (stick, Heal 3 as the user's world's Ringmasters): the Ringmaster
//! first sees it hurt, so only the real maximum HP shows it low. Then it fights on a ground of its level for 90 s.
//!
//! Checked: the first buff on the player comes soon after the join, the Ringmaster heals and never fights.
//! Lockstep v6. Needs `FLYFF_RESOURCE` and `FLYFF_V6_HOME`; `-- --nocapture` prints the numbers, `FLYFF_PARTY_LOG` the party log.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::indexing_slicing
)]

use anyhow::{Result, ensure};
use flyff_bot::bot::actions::combat::{AttackOpts, monsters_in_view};
use flyff_bot::bot::buffs::BUFF_SKILL;
use flyff_bot::playerbots::band::{PartyBook, PartyRules};
use flyff_bot::playerbots::brain::{BrainStats, Claims, HuntingMap, Status, Wits, grind};
use flyff_bot::playerbots::hunting::{GroundUse, MADRIGAL};
use flyff_bot::playerbots::names::{Archetype, Kind, personality};
use flyff_bot::playerbots::shop::ShopAccess;
use flyff_common::defs::skill::{SI_ASS_HEAL_HEALING, SI_ASS_HEAL_PATIENCE};
use flyff_e2e::rig::{Rig, gm, run_test};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The job change's Cheer Stick (Heal needs a stick in hand).
const CHEER_STICK: u32 = 8010;

#[test]
fn a_ringmaster_heals_the_player() {
    run_test(300, run(false)).unwrap();
}

/// The same with the bot's practised support skills (session 48, [`flyff_bot::playerbots::skills::practised`]: Heal 12 at 62
/// instead of the prerequisites' 3): its Heals must be larger.
#[test]
fn a_practised_ringmaster_heals_more() {
    run_test(300, run(true)).unwrap();
}

/// `practised`: the Ringmaster plays with the admin access (its skill floors, free casting, shop trips), as in the user's world.
async fn run(practised: bool) -> Result<()> {
    if std::env::var_os("FLYFF_PARTY_LOG").is_some() {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        let _ = tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_target(false),
            )
            .with(
                tracing_subscriber::filter::Targets::new()
                    .with_target("skill_refused", tracing::Level::DEBUG)
                    .with_target("party_trace", tracing::Level::DEBUG),
            )
            .try_init();
    }
    let rig = Arc::new(Rig::v6(2, 2).await?);
    let book = Arc::new(PartyBook::default());
    let stop = Arc::new(AtomicBool::new(false));
    let stats = Arc::new(BrainStats::default());
    // the Ringmaster's own maximum HP (its vitals), to check the one the player computes from its spawn
    let rm_max = Arc::new(std::sync::atomic::AtomicI32::new(0));
    let access = ShopAccess {
        addr: rig.addr(),
        token: rig.server.admin_token()?,
        table: Arc::new(rig.server.shop_table()),
    };
    let (r2, stop2, book2, s2, max2) = (
        Arc::clone(&rig),
        Arc::clone(&stop),
        Arc::clone(&book),
        Arc::clone(&stats),
        Arc::clone(&rm_max),
    );
    let task = tokio::spawn(async move {
        let access = access;
        let mut b = r2.bot(1).await?;
        b.wait_until(Duration::from_secs(30), |b| b.world_ready())
            .await?;
        gm(&mut b, "level JOB_RINGMASTER 62", 30).await?;
        gm(&mut b, &format!("createitem {CHEER_STICK} 1"), 20).await?;
        for (skill, level) in [(SI_ASS_HEAL_HEALING, 3), (SI_ASS_HEAL_PATIENCE, 4)] {
            gm(&mut b, &format!("skilllevel {skill} {level}"), 20).await?;
        }
        let p = (0..4000)
            .map(personality)
            .find(|p| p.archetype == Archetype::Ringmaster && p.kind == Kind::Casual)
            .unwrap();
        let table = r2.server.hunting_table();
        let (map, claims, crowd) = (
            HuntingMap::default(),
            Claims::default(),
            GroundUse::default(),
        );
        let wits = Wits {
            kit_level: 0,
            fashion: false,
            party_chatter: 100,
            gate: None,
            map: &map,
            claims: &claims,
            stats: &s2,
            table: &table,
            crowd: &crowd,
            job_changes: false,
            shops: practised.then_some(&access),
            party_rules: Some(PartyRules {
                parties: &book2,
                index: 1,
            }),
        };
        let report = |_: &Status| ();
        b.run_frames(60).await?;
        max2.store(b.fight().vitals.hp_max_seen, Ordering::Relaxed);
        b.wait_until(Duration::from_secs(300), |b| !b.party().invites.is_empty())
            .await?;
        grind(&mut b, 1, p, &wits, &stop2, &report).await?;
        anyhow::Ok(())
    });

    // the player: a level-60 Mercenary without armour on a ground of about its level
    let mut a = rig.bot(0).await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, "level JOB_BLADE 60", 30).await?;
    // takes damage, never dies (the wait for the first buff stands among the monsters)
    gm(&mut a, "undying2", 10).await?;
    let table = rig.server.hunting_table();
    let g = table
        .grounds
        .iter()
        .filter(|g| g.level.abs_diff(60) <= 4)
        .min_by_key(|g| g.level.abs_diff(60))
        .unwrap();
    let c = g.area.centre();
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport {} {:.0} {:.0}", g.world, c.x, c.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.run_frames(60 * 3).await?;
    // hurt to three quarters before the Ringmaster comes (it never sees the player at full HP)
    let most = a.fight().vitals.hp_max_seen.max(1);
    let t_hurt = a.frame() + 60 * 60;
    while a.frame() < t_hurt && a.fight().vitals.hp.unwrap_or(most) * 4 > most * 3 {
        let Some(m) = monsters_in_view(&a)
            .into_iter()
            .filter(|m| m.killable && !m.flying && m.dist < 25.0)
            .min_by(|x, y| x.dist.total_cmp(&y.dist))
        else {
            a.run_frames(30).await?;
            continue;
        };
        let mut opts = AttackOpts::melee();
        opts.within = Duration::from_secs(20);
        opts.stop_at_hp = Some(most * 3 / 4);
        a.attack_until_dead(m.id, m.pos, opts).await?;
    }
    let hurt = a.fight().vitals.hp.unwrap_or(most) as f32 / most as f32;
    // 1. the join in a calm place (Flaris): the first buff must come soon
    // Flaris, where a new character starts
    let town = flyff_sim::num::Vec3::new(6968.0, 100.0, 3329.0);
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport {MADRIGAL} {:.0} {:.0}", town.x, town.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    a.run_frames(60 * 2).await?;
    let name = Rig::name(1);
    gm(&mut a, &format!("summon {name}"), 60).await?;
    a.wait_until(Duration::from_secs(30), |b| b.player_named(&name).is_some())
        .await?;
    let member = a.player_named(&name).unwrap();
    // its maximum HP as a party member computes it (level, job and stamina of the spawn), before any buff
    let computed = a.max_hp_of(member.obj);
    let own = rm_max.load(Ordering::Relaxed);
    a.party_invite(member.id_player, false).await?;
    a.wait_until(Duration::from_secs(60), |b| {
        b.party()
            .party
            .as_ref()
            .is_some_and(|p| p.members.len() == 2)
    })
    .await?;
    // the first buff of the Ringmaster on the player
    let joined = a.frame();
    let first_buff = a
        .wait_until(Duration::from_secs(30), |b| {
            b.buffs().all().any(|e| e.kind == BUFF_SKILL)
        })
        .await
        .ok()
        .map(|_| (a.frame() - joined) as f32 / 60.0);
    let heals_before = stats.party_heals.load(Ordering::Relaxed);
    a.run_frames(60 * 10).await?;

    // 2. back on the ground, the Ringmaster summoned along: it first sees the player's HP in this fight
    a.expect_teleport();
    gm(
        &mut a,
        &format!("teleport {} {:.0} {:.0}", g.world, c.x, c.z),
        60,
    )
    .await?;
    a.wait_until(Duration::from_secs(30), |b| b.world_ready())
        .await?;
    gm(&mut a, &format!("summon {name}"), 60).await?;
    a.run_frames(60 * 2).await?;

    // fights for 90 s; notes its lowest HP share and every heal that landed on it
    let until = a.frame() + 60 * 90;
    let (mut kills, mut lowest) = (0, 1.0f32);
    while a.frame() < until {
        let Some(m) = monsters_in_view(&a)
            .into_iter()
            .filter(|m| m.killable && !m.flying && m.dist < 25.0)
            .min_by(|x, y| x.dist.total_cmp(&y.dist))
        else {
            a.run_frames(30).await?;
            continue;
        };
        let mut opts = AttackOpts::melee();
        opts.within = Duration::from_secs(20);
        if a.attack_until_dead(m.id, m.pos, opts).await?.killed {
            kills += 1;
        }
        // the lowest HP of a hit taken (between two fights the heals have topped it up)
        let most = a.fight().vitals.hp_max_seen.max(1) as f32;
        if let Some(hp) = a.fight().taken.iter().map(|h| h.hp_after).min() {
            lowest = lowest.min(hp as f32 / most);
        }
        if a.fight().vitals.dead {
            break;
        }
    }
    let eff = efficiency(&a, until - 60 * 90, until);
    let heals = stats.party_heals.load(Ordering::Relaxed);
    let assists = stats.party_assists.load(Ordering::Relaxed);
    let v = &a.fight().vitals;
    println!("practised {practised}: {eff}");
    println!(
        "the Ringmaster's maximum HP {own}, computed {computed:?}; on {} ({}): the player hurt to {:.0} % before the join, first buff {first_buff:?} s after it, {heals_before} heals by then; \
         {kills} kills, the player's lowest HP {:.0} %, dead {}; the Ringmaster: {heals} heals, {assists} assists, {} buffs, {} kills",
        g.name,
        g.level,
        hurt * 100.0,
        lowest * 100.0,
        v.dead,
        stats.party_buffs.load(Ordering::Relaxed),
        stats.kills.load(Ordering::Relaxed),
    );

    stop.store(true, Ordering::Relaxed);
    let t = async { task.await };
    tokio::pin!(t);
    loop {
        tokio::select! {
            r = &mut t => { r??; break; }
            r = a.run_frames(4) => r?,
        }
    }
    ensure!(
        computed == Some(own),
        "the Ringmaster's maximum HP computed {computed:?}, its own {own}"
    );
    ensure!(
        hurt < 0.7,
        "the player was not hurt before the join ({hurt})"
    );
    ensure!(
        lowest < 0.8,
        "the player was never hurt below 80 % ({lowest})"
    );
    ensure!(heals >= 1, "the Ringmaster never healed the player");
    // Heal 3 with the Ringmaster's INT restores about 440; practised (Heal 12) about 640
    let each = eff.healed as f32 / eff.heals.max(1) as f32;
    ensure!(
        if practised {
            each > 550.0
        } else {
            each < 500.0
        },
        "practised {practised}: {each:.0} HP a heal"
    );
    // with the admin access the bot's start makes its edits first (skills, free casting, the practised floors: ~2 s here)
    let first_by = if practised { 12.0 } else { 10.0 };
    ensure!(
        first_buff.is_some_and(|s| s < first_by),
        "the first buff came {first_buff:?} s after the join"
    );
    ensure!(
        assists == 0 && stats.kills.load(Ordering::Relaxed) == 0,
        "the Ringmaster fought ({assists} assists)"
    );
    Ok(())
}

/// How well the player was kept up between frames `from` and `to`, read from its own HP messages (`SetPointParam` and the hits
/// it took): the heals that landed (a rise of [`HEAL_MIN`] or more: the natural regeneration rises by less), their mean size,
/// the time from falling below 80 % to the next heal, and the time spent below 50 % and below 80 %.
#[derive(Debug, Default)]
struct Efficiency {
    heals: u32,
    healed: i64,
    /// Reaction times (seconds) from a fall below 80 % to the next heal.
    reactions: Vec<f32>,
    below_half_s: f32,
    below_80_s: f32,
    span_s: f32,
}

/// A rise of HP at least this large is a heal (the regeneration of a level-60 Blade standing is far less).
const HEAL_MIN: i32 = 150;

impl std::fmt::Display for Efficiency {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut r = self.reactions.clone();
        r.sort_by(f32::total_cmp);
        let med = r.get(r.len() / 2).copied().unwrap_or(f32::NAN);
        let worst = r.last().copied().unwrap_or(f32::NAN);
        write!(
            f,
            "efficiency: {} heals landed, {:.0} HP each, {:.0} HP/s healed; reaction below 80 %: median {med:.1} s, worst {worst:.1} s ({} falls); \
             below 50 % {:.0} % of the time, below 80 % {:.0} %",
            self.heals,
            self.healed as f32 / self.heals.max(1) as f32,
            self.healed as f32 / self.span_s.max(1.0),
            r.len(),
            100.0 * self.below_half_s / self.span_s.max(1.0),
            100.0 * self.below_80_s / self.span_s.max(1.0),
        )
    }
}

fn efficiency(a: &flyff_bot::bot::Bot, from: u64, to: u64) -> Efficiency {
    use flyff_bot::bot::fight::DST_HP;
    let fl = a.fight();
    let most = fl.vitals.hp_max_seen.max(1) as f32;
    // (seq, frame, hp): every HP the player was told, in order
    let mut line: Vec<(u64, u64, i32)> = fl
        .pools
        .iter()
        .filter(|(_, f, d, _)| *d == DST_HP && (from..to).contains(f))
        .map(|(s, f, _, v)| (*s, *f, *v))
        .chain(
            fl.taken
                .iter()
                .filter(|h| (from..to).contains(&h.frame))
                .map(|h| (h.seq, h.frame, h.hp_after)),
        )
        .collect();
    line.sort_by_key(|(s, _, _)| *s);
    let mut e = Efficiency {
        span_s: (to - from) as f32 / 60.0,
        ..Default::default()
    };
    let mut fell_at: Option<u64> = None;
    for w in line.windows(2) {
        let ((_, f0, h0), (_, f1, h1)) = (w[0], w[1]);
        let dt = (f1 - f0) as f32 / 60.0;
        let share = h0 as f32 / most;
        if share < 0.5 {
            e.below_half_s += dt;
        }
        if share < 0.8 {
            e.below_80_s += dt;
            fell_at.get_or_insert(f0);
        }
        if h1 - h0 >= HEAL_MIN {
            e.heals += 1;
            e.healed += i64::from(h1 - h0);
            if let Some(at) = fell_at.take() {
                e.reactions.push((f1 - at) as f32 / 60.0);
            }
        }
        if h1 as f32 / most >= 0.8 {
            fell_at = None;
        }
    }
    e
}
