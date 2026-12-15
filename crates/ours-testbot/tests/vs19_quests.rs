//! VS19 port step 2.3 (`Documents\Flyff\notes\vs19-port-plan.md`): the first job change of each class through its
//! real quest chain on retail V15 data (VS19), with `fast_jobchange` off. A bot talks to the NPCs the way a player
//! clicks: `#init`, then the quest's key, then the offered answers (`QUEST_BEGIN_YES`, `QUEST_END_COMPLETE`).
//! GM commands stand in for walking and grinding only: the level (15), the travel to each NPC, the monsters to kill
//! (one-hit mode), the items a quest asks to collect.

#![allow(clippy::unwrap_used, clippy::print_stderr)]

use flyff_proto::pb;
use ours_testbot::{Bot, get_json, post_json};
use ours_testkit::{TestServer, TestServerOptions, resource_vs19_from_env};
use serde_json::json;

/// `OBJMSG_ATK1`.
const ATK1: u32 = 29;
/// `QS_END`: a finished quest.
const QS_END: u32 = 14;

fn start() -> Option<TestServer> {
    let Some(res) = resource_vs19_from_env() else {
        eprintln!("skipped: set FLYFF_RESOURCE_VS19 to the VS19 Resource folder to run this test");
        return None;
    };
    // the NPC dialogs of the repo (`content/npc`), as the real homes have them (`paths.npc_scripts_dir`)
    let npc = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/npc").replace('\\', "/");
    Some(
        TestServer::start(
            TestServerOptions {
                resource: Some(res),
                ..Default::default()
            }
            .with("paths.npc_scripts_dir", npc)
            .with("features.fast_jobchange", false),
        )
        .unwrap(),
    )
}

/// Runs a GM line as `character` through the admin console (loopback acts as the owner).
fn gm(server: &TestServer, character: &str, line: &str) {
    let addr = server.addr();
    let body = json!({"line": line, "as": character});
    let (status, v) = server.stepping(600, || {
        post_json(addr, "/admin/api/console", &body).unwrap()
    });
    assert_eq!(status, 200, "{line}: {v}");
    assert_eq!(v["result"], "ok", "{line}: {v}");
}

/// One player of the test: the bot, its character name and object id.
struct Player {
    bot: Bot,
    name: String,
    me: u32,
}

impl Player {
    fn new(server: &TestServer, account: &str, name: &str) -> Player {
        let mut bot = Bot::connect(server, account).unwrap();
        let slot = bot.create_character(server, 0, name).unwrap();
        bot.enter_world(server, &slot).unwrap();
        let me = bot.spawn_self.as_ref().unwrap().0;
        Player {
            bot,
            name: name.to_owned(),
            me,
        }
    }

    fn gm(&self, server: &TestServer, line: &str) {
        gm(server, &self.name, line);
    }

    /// Travels to the NPC with `character.inc` key `key` (world 1) and returns its object id.
    fn go_to_npc(&mut self, server: &TestServer, key: &str) -> u32 {
        let addr = server.addr();
        let path = format!("/admin/api/world/find?q={key}");
        let (status, found) = server.stepping(600, || get_json(addr, &path).unwrap());
        assert_eq!(status, 200, "{found}");
        let (x, z) = found["hits"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["kind"] == "npc" && h["world"] == 1)
            .and_then(|h| Some((h.get("x")?.as_f64()?, h.get("z")?.as_f64()?)))
            .unwrap_or_else(|| panic!("{key} not found: {found}"));
        let mark = self.bot.received.len();
        self.gm(server, &format!("/teleport 1 {x} {z}"));
        let find = |b: &Bot| {
            b.received[mark..].iter().find_map(|m| match &m.msg {
                Some(pb::server_msg::Msg::SpawnNpc(s))
                    if s.npc
                        .as_ref()
                        .is_some_and(|n| n.character_key.eq_ignore_ascii_case(key)) =>
                {
                    Some((m.obj_id, s.obj.as_ref()?.pos?))
                }
                _ => None,
            })
        };
        // after a short hop the NPC may already be in view (no new spawn): fall back to any earlier spawn
        let seen = self
            .bot
            .wait_until(server, 150, &format!("{key} in view"), |b| {
                find(b).is_some()
            });
        let (npc, at) = match seen {
            Ok(()) => find(&self.bot).unwrap(),
            Err(_) => self
                .bot
                .received
                .iter()
                .rev()
                .find_map(|m| match &m.msg {
                    Some(pb::server_msg::Msg::SpawnNpc(s))
                        if s.npc
                            .as_ref()
                            .is_some_and(|n| n.character_key.eq_ignore_ascii_case(key)) =>
                    {
                        Some((m.obj_id, s.obj.as_ref()?.pos?))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{key}: never in view")),
        };
        // stand where it stands, height included (the menu range is 3D)
        self.gm(server, &format!("/goto {} {} {}", at.x, at.y, at.z));
        self.bot.wait_until(server, 20, "settle", |_| false).ok();
        npc
    }

    /// Sends one dialog request and returns the ops of the answer (empty when none came).
    fn say(
        &mut self,
        server: &TestServer,
        npc: u32,
        key: &str,
        param: u32,
        quest: u32,
    ) -> Vec<pb::DialogOp> {
        let mark = self.bot.received.len();
        // the server throttles dialog requests (400 ms): give it the time
        self.bot.wait_until(server, 12, "throttle", |_| false).ok();
        self.bot
            .send(pb::client_envelope::Msg::ScriptDlg(pb::ScriptDlg {
                npc_obj_id: npc,
                key: key.to_owned(),
                param: param as i32,
                quest_id: quest as i32,
            }))
            .unwrap();
        let got = self.bot.wait_until(server, 60, "a dialog answer", |b| {
            b.received[mark..]
                .iter()
                .any(|m| matches!(m.msg, Some(pb::server_msg::Msg::DialogOps(_))))
        });
        if got.is_err() {
            return Vec::new();
        }
        self.bot.received[mark..]
            .iter()
            .filter_map(|m| match &m.msg {
                Some(pb::server_msg::Msg::DialogOps(d)) => Some(d.ops.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }

    /// The last known state of quest `q` (`SetQuest`), if any.
    fn quest_state(&self, q: u32) -> Option<u32> {
        self.bot.received.iter().rev().find_map(|m| match &m.msg {
            Some(pb::server_msg::Msg::SetQuest(s)) => s
                .quest
                .as_ref()
                .filter(|x| x.quest_id == q)
                .map(|x| x.state),
            _ => None,
        })
    }

    /// Talks to `npc` about quest `q` like a player: `#init`, then the quest's key, then its answers, until `done`
    /// holds or nothing about `q` is offered any more. Returns the texts seen (for failure reports).
    fn talk_quest(
        &mut self,
        server: &TestServer,
        npc: u32,
        q: u32,
        done: impl Fn(&Player) -> bool,
    ) -> Vec<String> {
        let mut seen = Vec::new();
        let mut ops = self.say(server, npc, "", 0, 0);
        for _ in 0..8 {
            if done(self) {
                break;
            }
            for op in &ops {
                if let Some(pb::dialog_op::Op::Say(t)) = &op.op {
                    seen.push(t.text.chars().take(60).collect());
                }
            }
            // the quest's own buttons first (answers), then its entries in the quest lists
            let pick = ops
                .iter()
                .filter_map(|op| match &op.op {
                    Some(pb::dialog_op::Op::AddAnswer(k)) => Some((0, k)),
                    Some(pb::dialog_op::Op::NewQuest(k))
                    | Some(pb::dialog_op::Op::CurrQuest(k)) => Some((1, k)),
                    Some(pb::dialog_op::Op::AddKey(k)) => Some((2, k)),
                    _ => None,
                })
                .filter(|(_, k)| {
                    k.quest_id == q && !k.key.ends_with("_NO") && !k.key.ends_with("_FAIL")
                })
                .min_by_key(|(rank, _)| *rank)
                .map(|(_, k)| k.clone());
            let Some(k) = pick else { break };
            seen.push(format!("[{} {}]", k.word, k.key));
            ops = self.say(server, npc, &k.key, k.param, k.quest_id);
        }
        seen
    }

    /// Kills `count` monsters of `mover` (name) spawned at the player's feet, in one-hit mode.
    fn kill(&mut self, server: &TestServer, mover: &str, mover_id: u32, count: usize) {
        let mark = self.bot.received.len();
        self.gm(server, &format!("/cn {mover} {count} 0"));
        let spawned = |b: &Bot| -> Vec<u32> {
            b.received[mark..]
                .iter()
                .filter_map(|m| match &m.msg {
                    Some(pb::server_msg::Msg::SpawnNpc(s))
                        if s.obj.as_ref().is_some_and(|o| o.index == mover_id) =>
                    {
                        Some(m.obj_id)
                    }
                    _ => None,
                })
                .collect()
        };
        self.bot
            .wait_until(server, 60, &format!("{count} {mover}"), |b| {
                spawned(b).len() >= count
            })
            .unwrap();
        for target in spawned(&self.bot) {
            for _ in 0..20 {
                let dead = |b: &Bot| {
                    b.received.iter().any(|m| {
                        m.obj_id == target
                            && matches!(m.msg, Some(pb::server_msg::Msg::MoverDeath(_)))
                    })
                };
                if dead(&self.bot) {
                    break;
                }
                let before = self.bot.received.len();
                self.bot
                    .send(pb::client_envelope::Msg::MeleeAttackReq(
                        pb::MeleeAttackReq {
                            atk_msg: ATK1,
                            target,
                            param2: 0,
                            param3: 0,
                        },
                    ))
                    .unwrap();
                let me = self.me;
                let _ = self.bot.wait_until(server, 60, "the swing", |b| {
                    b.received[before..].iter().any(|m| match &m.msg {
                        Some(pb::server_msg::Msg::Damage(d)) => d.attacker == me,
                        Some(pb::server_msg::Msg::MoverDeath(_)) => m.obj_id == target,
                        _ => false,
                    })
                });
            }
        }
    }

    /// The jobs the server told the player, in order (`JobChanged`).
    fn job_changes(&self) -> Vec<i32> {
        self.bot
            .received
            .iter()
            .filter_map(|m| match &m.msg {
                Some(pb::server_msg::Msg::JobChanged(j)) => Some(j.job),
                _ => None,
            })
            .collect()
    }
}

/// One quest of a chain: where it starts and ends, and what it needs in between.
struct Step {
    quest: u32,
    name: &'static str,
    giver: &'static str,
    ender: &'static str,
    /// `(monster name, mover id, count)` to kill while it runs.
    kills: Vec<(&'static str, u32, usize)>,
    /// `(item name, count)` to collect while it runs.
    items: Vec<(&'static str, u32)>,
}

/// Runs a chain on a fresh level-15 Vagrant and returns the player.
fn run_chain(server: &TestServer, account: &str, name: &str, chain: &[Step]) -> Player {
    let mut p = Player::new(server, account, name);
    p.gm(server, "/lv vagrant 15");
    p.gm(server, "/ok");
    for step in chain {
        let npc = p.go_to_npc(server, step.giver);
        let q = step.quest;
        let seen = p.talk_quest(server, npc, q, |p| p.quest_state(q).is_some());
        assert!(
            p.quest_state(q).is_some(),
            "{}: not accepted at {}; dialog: {seen:?}",
            step.name,
            step.giver
        );
        for &(mover, id, count) in &step.kills {
            p.kill(server, mover, id, count);
        }
        for &(item, count) in &step.items {
            p.gm(server, &format!("/ci {item} {count}"));
        }
        let npc = p.go_to_npc(server, step.ender);
        let seen = p.talk_quest(server, npc, q, |p| p.quest_state(q) == Some(QS_END));
        assert_eq!(
            p.quest_state(q),
            Some(QS_END),
            "{}: not completed at {}; dialog: {seen:?}",
            step.name,
            step.ender
        );
        eprintln!("{name}: {} done", step.name);
    }
    p
}

const MI_AIBATT1: u32 = 20;

/// Mercenary (VS19 `propQuest.inc`): BFTRN at Mustang (10 Aibatts), TRN1 Mustang -> Andy (5 Twinkle Stones),
/// TRN2 Andy -> Langdrong (gives the letter item), TRN3 Langdrong -> Hyuit (the letter, 1 Babari); Hyuit's
/// `#questEndComplete` changes the job to Mercenary (`mafl_hyuit.lua`).
#[test]
fn first_job_change_mercenary() {
    let Some(server) = start() else { return };
    // ids from the loaded data's own defines (upstream's generated constants are VS22's)
    let data = server.handle().data();
    let q = |name: &str| {
        data.defines
            .value_u32(name)
            .unwrap_or_else(|| panic!("no define {name}"))
    };
    let chain = [
        Step {
            quest: q("QUEST_VOCMER_BFTRN"),
            name: "QUEST_VOCMER_BFTRN",
            giver: "MaFl_Mustang",
            ender: "MaFl_Mustang",
            kills: vec![("MI_AIBATT1", MI_AIBATT1, 10)],
            items: vec![],
        },
        Step {
            quest: q("QUEST_VOCMER_TRN1"),
            name: "QUEST_VOCMER_TRN1",
            giver: "MaFl_Mustang",
            ender: "MaFl_Andy",
            kills: vec![],
            items: vec![("II_GEN_GEM_GEM_TWINKLESTONE", 5)],
        },
        Step {
            quest: q("QUEST_VOCMER_TRN2"),
            name: "QUEST_VOCMER_TRN2",
            giver: "MaFl_Andy",
            ender: "MaFl_Langdrong",
            kills: vec![],
            items: vec![],
        },
        Step {
            quest: q("QUEST_VOCMER_TRN3"),
            name: "QUEST_VOCMER_TRN3",
            giver: "MaFl_Langdrong",
            ender: "MaFl_Hyuit",
            kills: vec![("MI_BABARI", q("MI_BABARI"), 1)],
            items: vec![],
        },
    ];
    let p = run_chain(&server, "jobmer", "JobMer", &chain);
    let jobs = p.job_changes();
    eprintln!("job changes: {jobs:?}");
    assert_eq!(
        jobs.last(),
        Some(&1),
        "not a Mercenary (JOB_MERCENARY 1) after the chain: {jobs:?}"
    );
}

/// A chain of four quests `QUEST_VOC<cls>_BFTRN`, `_TRN1`, `_TRN2`, `_TRN3` as the data defines them: `npcs` are
/// the five NPCs in order (BFTRN giver = ender, TRN1 ender, TRN2 ender, TRN3 ender), `first_kill` the BFTRN
/// monster (10), `stones` the TRN1 collect item and count, `boss` the TRN3 monster (1).
fn class_chain(
    server: &TestServer,
    cls: &str,
    npcs: [&'static str; 4],
    first_kill: &'static str,
    stones: (&'static str, u32),
    boss: &'static str,
) -> Vec<Step> {
    let data = server.handle().data();
    let id = |name: &str| {
        data.defines
            .value_u32(name)
            .unwrap_or_else(|| panic!("no define {name}"))
    };
    let q = |suffix: &str| -> (u32, &'static str) {
        let name: &'static str = Box::leak(format!("QUEST_VOC{cls}_{suffix}").into_boxed_str());
        (id(name), name)
    };
    let [a, b, c, d] = npcs;
    let (bf, bf_name) = q("BFTRN");
    let (t1, t1_name) = q("TRN1");
    let (t2, t2_name) = q("TRN2");
    let (t3, t3_name) = q("TRN3");
    vec![
        Step {
            quest: bf,
            name: bf_name,
            giver: a,
            ender: a,
            kills: vec![(first_kill, id(first_kill), 10)],
            items: vec![],
        },
        Step {
            quest: t1,
            name: t1_name,
            giver: a,
            ender: b,
            kills: vec![],
            items: vec![stones],
        },
        Step {
            quest: t2,
            name: t2_name,
            giver: b,
            ender: c,
            kills: vec![],
            items: vec![],
        },
        Step {
            quest: t3,
            name: t3_name,
            giver: c,
            ender: d,
            kills: vec![(boss, id(boss), 1)],
            items: vec![],
        },
    ]
}

/// Acrobat: Hent (Darkon, 10 Aibatts), Hent -> Pyre (10 Twinkle Stones), Pyre -> Tucani (Flaris), Tucani ->
/// Tailer (the letter, 1 Shuraiture); Tailer's `#questEndComplete` makes an Acrobat (`mada_tailer.lua`).
#[test]
fn first_job_change_acrobat() {
    let Some(server) = start() else { return };
    let chain = class_chain(
        &server,
        "ACR",
        ["MaDa_Hent", "MaDa_Pyre", "MaFl_Tucani", "MaDa_Tailer"],
        "MI_AIBATT1",
        ("II_GEN_GEM_GEM_TWINKLESTONE", 10),
        "MI_SHURAITURE",
    );
    let p = run_chain(&server, "jobacr", "JobAcr", &chain);
    let jobs = p.job_changes();
    assert_eq!(
        jobs.last(),
        Some(&2),
        "not an Acrobat (JOB_ACROBAT 2): {jobs:?}"
    );
}

/// Assist: Elic (10 Aibatts), Elic -> Maki (5 Forform gems), Maki -> Goripeg, Goripeg -> Kidmen (the letter,
/// 1 Chaner); Kidmen's `#questEndComplete` makes an Assist (`mafl_kidmen.lua`).
#[test]
fn first_job_change_assist() {
    let Some(server) = start() else { return };
    let chain = class_chain(
        &server,
        "ASS",
        ["MaFl_Elic", "MaFl_Maki", "MaFl_Goripeg", "MaFl_Kidmen"],
        "MI_AIBATT1",
        ("II_GEN_GEM_GEM_FORFORM", 5),
        "MI_CHANER",
    );
    let p = run_chain(&server, "jobhealer", "JobHealer", &chain);
    let jobs = p.job_changes();
    assert_eq!(
        jobs.last(),
        Some(&3),
        "not an Assist (JOB_ASSIST 3): {jobs:?}"
    );
}

/// Magician: Wingyei (Saint Morning, 10 Aibatt3), Wingyei -> Hee (10 Twinkle Stones), Hee -> Hastan (Flaris),
/// Hastan -> Lopaze (the letter, 1 Seido); Lopaze's `#questEndComplete` makes a Magician (`masa_lopaze.lua`).
#[test]
fn first_job_change_magician() {
    let Some(server) = start() else { return };
    let chain = class_chain(
        &server,
        "MAG",
        ["MaSa_Wingyei", "MaSa_Hee", "MaFl_Hastan", "MaSa_Lopaze"],
        "MI_AIBATT3",
        ("II_GEN_GEM_GEM_TWINKLESTONE", 10),
        "MI_SEIDO",
    );
    let p = run_chain(&server, "jobmag", "JobMag", &chain);
    let jobs = p.job_changes();
    assert_eq!(
        jobs.last(),
        Some(&4),
        "not a Magician (JOB_MAGICIAN 4): {jobs:?}"
    );
}
