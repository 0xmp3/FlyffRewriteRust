//! The quest conversation before v15 (`__IMPROVE_QUEST_INTERFACE`): running quests first, several offers as plain keys, a single one at once.
//! Needs `FLYFF_RESOURCE` (the v6 client data) and `FLYFF_V6_HOME`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use anyhow::{Context, Result, ensure};
use flyff_e2e::bot::Bot;
use flyff_e2e::rig::{Rig, gm, run_test};

/// Mikyel's request quests of a Vagrant at level 7 (2000, 2001, 2002); 2000 wants five Chupims' gems.
/// 2001 and 2002 have the same title, and `AddKeyButton` ignores a word that is already there: one key for both, the first one's.
const OFFERS: [u32; 2] = [2000, 2001];
const NPC: &str = "MaFl_Mikyel";
/// `II_GEN_GEM_GEM_CHUPIM`.
const CHUPIM: u32 = 2953;

/// The quests offered as keys.
fn offers(b: &Bot) -> Vec<u32> {
    let keys = &b.dialog().keys;
    keys.iter()
        .filter(|k| k.key == "QUEST_BEGIN")
        .map(|k| k.quest_id)
        .collect()
}

/// The answers: the key and its quest.
fn answers(b: &Bot) -> Vec<(&str, u32)> {
    let a = &b.dialog().answers;
    a.iter().map(|k| (k.key.as_str(), k.quest_id)).collect()
}

async fn conversation() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let (_, x, z) = rig.find("Mikyel").await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, "level vagrant 7", 30).await?;
    gm(&mut b, &format!("teleport 1 {x} {z}"), 120).await?;
    let npc = b.find_npc(NPC).context("no Mikyel in view")?.id;

    // three offers (two titles): keys in the order of the data, then the script's own; no quest lists
    let r = b.npc_open(npc).await?;
    println!("{:?}", r.ops);
    ensure!(offers(&b) == OFFERS, "offers {:?}", offers(&b));
    ensure!(r.said.len() == 1 && r.offers("Introduction"), "{r:?}");
    ensure!(b.dialog().new_quests.is_empty() && b.dialog().current_quests.is_empty());

    // one is chosen: its text, Yes / No, and only the script's keys stay
    let word = b.dialog().keys[0].word.clone();
    b.dialog_key(&word).await?;
    ensure!(
        answers(&b) == [("QUEST_BEGIN_YES", 2000), ("QUEST_BEGIN_NO", 2000)],
        "{:?}",
        answers(&b)
    );
    ensure!(offers(&b).is_empty() && b.dialog().button("Introduction").is_some());
    let r = b.dialog_answer("QUEST_BEGIN_YES").await?;
    ensure!(!r.ops.iter().any(|o| o.starts_with("remove_all")), "{r:?}");

    // the running quest comes first, then the other offers
    b.npc_open(npc).await?;
    ensure!(answers(&b) == [("QUEST_END", 2000)], "{:?}", answers(&b));
    ensure!(offers(&b).is_empty(), "offers beside a running quest");
    b.dialog_answer("QUEST_END").await?;
    ensure!(offers(&b) == OFFERS[1..], "offers {:?}", offers(&b));

    // two running quests one after the other; the single offer left begins at once
    gm(&mut b, "bq 2001", 30).await?;
    b.npc_open(npc).await?;
    ensure!(answers(&b) == [("QUEST_END", 2000)], "{:?}", answers(&b));
    b.dialog_answer("QUEST_END").await?;
    ensure!(answers(&b) == [("QUEST_END", 2001)], "{:?}", answers(&b));
    b.dialog_answer("QUEST_END").await?;
    ensure!(
        answers(&b) == [("QUEST_BEGIN_YES", 2002), ("QUEST_BEGIN_NO", 2002)],
        "{:?}",
        answers(&b)
    );

    // a finished one is completed; the quest behind it is skipped until the next conversation (the original's index)
    gm(&mut b, &format!("createitem {CHUPIM} 5"), 30).await?;
    b.npc_open(npc).await?;
    ensure!(
        answers(&b) == [("QUEST_END_COMPLETE", 2000)],
        "{:?}",
        answers(&b)
    );
    b.dialog_answer("QUEST_END_COMPLETE").await?;
    ensure!(b.items().find(CHUPIM).is_none(), "the gems were not taken");
    ensure!(
        answers(&b).first() == Some(&("QUEST_BEGIN_YES", 2002)),
        "{:?}",
        answers(&b)
    );
    b.npc_open(npc).await?;
    ensure!(answers(&b) == [("QUEST_END", 2001)], "{:?}", answers(&b));
    Ok(())
}

#[test]
fn running_quests_come_first_and_offers_are_keys() {
    run_test(60, conversation()).unwrap();
}

/// Juria's "Introduction" key carries the value 1 (`AddKey("Introduction", "Introduction", 1)`), and her answer reads it
/// with `GetVal()`: with 0 (V15's rule) she says nothing. Review part 5, T1.
async fn key_value() -> Result<()> {
    let rig = Rig::v6(1, 1).await?;
    let (_, x, z) = rig.find("Juria").await?;
    let mut b = rig.bot(0).await?;
    gm(&mut b, &format!("teleport 1 {x} {z}"), 120).await?;
    let npc = b.find_npc("MaFl_Juria").context("no Juria in view")?.id;
    b.npc_open(npc).await?;
    let key = b
        .dialog()
        .button("Introduction")
        .context("no Introduction key")?;
    ensure!(key.param == 1, "Introduction carries {}", key.param);
    let r = b.dialog_key("Introduction").await?;
    ensure!(
        r.said.iter().any(|s| s.contains("My name is Juria")),
        "{r:?}"
    );
    Ok(())
}

#[test]
fn a_key_keeps_its_value() {
    run_test(60, key_value()).unwrap();
}
