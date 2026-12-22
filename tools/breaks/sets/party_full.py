"""Break sets for crates/ours-actor/tests/party_full.rs (format: ../README.md)."""
from paths import G, ROOT

PT = G + "social/party/"
LOOT = G + "item/loot/party.rs"
VERB = ROOT + "crates/ours-actor/src/systems/party.rs"

SETS = {
    # #98: the round-robin cursor, and a member's request that must not be stored in silence
    "social_share": ("party_full", "item_share_modes", [
        ("cursor: a new party starts at the member", PT + "model.rs", "            loot_cursor: leader.id,\n", "            loot_cursor: member.id,\n"),
        ("cursor: stays after leader mode", LOOT, "    write_cursor(ctx.store, link, receiver_c);\n", "    if link.item_share != ItemShareMode::Leader {\n        write_cursor(ctx.store, link, receiver_c);\n    }\n"),
        ("cursor: stays after finder mode", LOOT, "    write_cursor(ctx.store, link, receiver_c);\n", "    if link.item_share != ItemShareMode::Finder {\n        write_cursor(ctx.store, link, receiver_c);\n    }\n"),
        ("item mode: a member's is stored in silence", PT + "names.rs", "    if p.leader_id() != Some(character) {\n        return;\n    }\n    p.item_share = mode;\n", "    if p.leader_id() != Some(character) {\n        p.item_share = mode;\n        sync_links(svc, ctx, pid);\n        return;\n    }\n    p.item_share = mode;\n"),
        # the same without `sync_links`: a pickup cannot see it (review of #149)
        ("item mode: a member's is stored in the party only", PT + "names.rs", "    if p.leader_id() != Some(character) {\n        return;\n    }\n    p.item_share = mode;\n", "    if p.leader_id() != Some(character) {\n        p.item_share = mode;\n        return;\n    }\n    p.item_share = mode;\n"),
    ]),
    # the first from the tier-2 wider review (#71, issue #106), where no test caught it; its test since #98
    "social_share_world": ("party_full", "another_world_gets_no_share", [
        ("share: any world counts", PT + "share.rs", "                    && m.world == pc.world\n", "                    && true\n"),
        ("exp: any world counts", G + "stats/exp_share.rs", "                && m.core.world == origin.world\n", "                && true\n"),
        ("exp: the split counts a member out of range", G + "stats/exp_share.rs", "        party_level_mode(f_exp, &levels, floor)\n", "        let mut all = levels.clone();\n        if p.size() as usize > members.len() {\n            all.push(max_level);\n        }\n        party_level_mode(f_exp, &all, floor)\n"),
    ]),
    # #98: what the server holds after a request it ignores, and Sphere Circle
    "social_advanced": ("party_full", "advanced_party_contribution_points_and_skills", [
        ("exp mode: stored in a normal party", PT + "names.rs", "    if p.leader_id() != Some(character) || p.kind != PartyKind::Advanced {\n        return;\n    }\n    p.exp_share = mode;\n", "    if p.leader_id() != Some(character) || p.kind != PartyKind::Advanced {\n        if p.kind != PartyKind::Advanced {\n            p.exp_share = mode;\n        }\n        return;\n    }\n    p.exp_share = mode;\n"),
        ("exp mode: a member's is stored in silence", PT + "names.rs", "    if p.leader_id() != Some(character) || p.kind != PartyKind::Advanced {\n        return;\n    }\n    p.exp_share = mode;\n", "    if p.leader_id() != Some(character) || p.kind != PartyKind::Advanced {\n        if p.leader_id() != Some(character) {\n            p.exp_share = mode;\n        }\n        return;\n    }\n    p.exp_share = mode;\n"),
        ("troupe: below level 10 in silence", PT + "names.rs", "        || p.level < ADVANCED_MIN_LEVEL\n    {\n        return;\n", "        || p.level < ADVANCED_MIN_LEVEL\n    {\n        if p.level < ADVANCED_MIN_LEVEL\n            && let Some(q) = svc.social.party.get_mut(pid)\n        {\n            q.kind = PartyKind::Advanced;\n        }\n        return;\n"),
        ("troupe: a member's in silence", PT + "names.rs", "        || p.level < ADVANCED_MIN_LEVEL\n    {\n        return;\n", "        || p.level < ADVANCED_MIN_LEVEL\n    {\n        if p.leader_id() != Some(character)\n            && let Some(q) = svc.social.party.get_mut(pid)\n        {\n            q.kind = PartyKind::Advanced;\n        }\n        return;\n"),
        ("call: a normal party's reaches the others", PT + "skills.rs", "    if p.leader_id() != Some(character) || p.kind != flyff_rules::social::PartyKind::Advanced {\n        return;\n", "    if p.leader_id() != Some(character) || p.kind != flyff_rules::social::PartyKind::Advanced {\n        if p.kind != flyff_rules::social::PartyKind::Advanced {\n            let objs: Vec<ObjId> = p.online_objs().filter(|o| *o != who.0).collect();\n            to_list(svc, ctx, &objs, pb::PartySkillCall { leader_pos: None });\n        }\n        return;\n"),
        ("call: a member's reaches the others", PT + "skills.rs", "    if p.leader_id() != Some(character) || p.kind != flyff_rules::social::PartyKind::Advanced {\n        return;\n", "    if p.leader_id() != Some(character) || p.kind != flyff_rules::social::PartyKind::Advanced {\n        if p.leader_id() != Some(character) {\n            let objs: Vec<ObjId> = p.online_objs().filter(|o| *o != who.0).collect();\n            to_list(svc, ctx, &objs, pb::PartySkillCall { leader_pos: None });\n        }\n        return;\n"),
        ("link attack: a refused one still costs", PT + "skills.rs", "    if p.point < cost || (!cash && p.mode_ms[mode] != 0) {\n        return;\n", "    if p.point < cost || (!cash && p.mode_ms[mode] != 0) {\n        p.point -= cost;\n        return;\n"),
        ("sphere circle: the member in the header", PT + "skills.rs", ".to_session(sid, target.0, pb::PartySkillSphereCircle {});", ".to_session(sid, o.0, pb::PartySkillSphereCircle {});"),
        ("sphere circle: free", PT + "skills.rs", "            deduct_cost(svc, ctx, pid, cost);\n        }\n        ST_RETREAT => {\n", "            deduct_cost(svc, ctx, pid, 0);\n        }\n        ST_RETREAT => {\n"),
        ("sphere circle: refused with another code", PT + "skills.rs", "                error(ctx, who.0, ERROR_NOTTARGET, m.skill as u32);\n", "                error(ctx, who.0, ERROR_NOTPARTYPOINT, m.skill as u32);\n"),
        ("verb: sphere circle dropped by the filter", VERB, "                        || matches!(e.msg, Msg::PartySkillSphereCircle(_))\n", "                        || false\n"),
    ]),
    # #91: retail's IsValidArea is strict
    "social_share_range": ("party_full", "item_share_range_is_strict", [
        ("share: range x2", PT + "share.rs", "(m.pos - pc.pos).length_squared() < r2", "(m.pos - pc.pos).length_squared() < r2 * 4.0"),
        ("share: 32.0 m counts", PT + "share.rs", "(m.pos - pc.pos).length_squared() < r2", "(m.pos - pc.pos).length_squared() <= r2"),
    ]),
}
