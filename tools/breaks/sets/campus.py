"""Break sets for crates/ours-actor/tests/campus.rs (format: ../README.md)."""
from paths import G, R, ROOT

INVITE = G + "social/campus/invite.rs"
VERB = ROOT + "crates/ours-actor/src/systems/campus.rs"

SETS = {
    # from the tier-2 wider review (#71, issue #106); was `social_c` in its scratch driver
    "campus_rewards": ("campus", "master_pupil_rewards_and_graduation", [
        ("graduation at 76", G + "social/campus/points.rs", "    if level == CAMPUS_GRADUATION_LEVEL {", "    if level == CAMPUS_GRADUATION_LEVEL + 1 {"),
        ("reward for any lower row", G + "social/campus/points.rs", "cfg.rewards.iter().find(|r| r.level == level)", "cfg.rewards.iter().find(|r| r.level <= level)"),
        ("campus quest not asked", INVITE, "        if !quests_done(ctx, r.who) {", "        if false {"),
        ("the quest text names the pupil", INVITE, "TID_GAME_TS_NOTQUEST, quoted(&r.name)", "TID_GAME_TS_NOTQUEST, quoted(&t.name)"),
    ]),
    # the invite refusals of IsInviteAble (#101)
    "campus_points": ("campus", "invite_refused_for_negative_points", [
        ("my points not asked", INVITE, "    if rp < 0 {", "    if false {"),
        ("your points not asked", INVITE, "    if tp < 0 {", "    if false {"),
        ("my points from 1", INVITE, "    if rp < 0 {", "    if rp < 1 {"),
        ("your points from 1", INVITE, "    if tp < 0 {", "    if tp < 1 {"),
        ("your points first", INVITE, "    if rp < 0 {", "    if rp < 0 && tp >= 0 {"),
        ("refused but sent anyway", INVITE, "    if !invite_able(svc, ctx, req, tgt) {", "    if !invite_able(svc, ctx, req, tgt) && false {"),
    ]),
    "campus_already": ("campus", "invite_refused_for_a_pupil_with_a_campus", [
        ("a taken pupil is invited", INVITE, "        if campus.campus_of(t.character).is_some() {", "        if false {"),
        ("a taken pupil invites", INVITE, "        if campus.campus_of(r.character).is_some() {", "        if false {"),
        ("names the master who asks", INVITE, "TID_GAME_TS_ALREADY, quoted(&t.name)", "TID_GAME_TS_ALREADY, quoted(&r.name)"),
        ("names the master who is asked", INVITE, "TID_GAME_TS_ALREADY, quoted(&r.name)", "TID_GAME_TS_ALREADY, quoted(&t.name)"),
        ("campus before your points", INVITE, "    if tp < 0 {", "    if tp < 0 && campus.campus_of(t.character).is_none() {"),
        ("campus before my points", INVITE, "    if rp < 0 {", "    if rp < 0 && campus.campus_of(r.character).is_none() {"),
    ]),
    "campus_level": ("campus", "invite_refused_by_level_and_job", [
        ("master from 90", R + "social/relation.rs", "    level >= CAMPUS_MASTER_LEVEL", "    level >= CAMPUS_MASTER_LEVEL - 1"),
        ("master from 92", R + "social/relation.rs", "    level >= CAMPUS_MASTER_LEVEL", "    level > CAMPUS_MASTER_LEVEL"),
        ("any job a pupil", R + "social/relation.rs", "    job < max_expert", "    job < max_expert * 9"),
        ("only a vagrant a pupil", R + "social/relation.rs", "    job < max_expert", "    job < max_expert.min(1)"),
        ("a magician is no pupil", R + "social/relation.rs", "    job < max_expert", "    job < max_expert - 2"),
        ("level before your points", INVITE, "    if tp < 0 {", "    if tp < 0 && r.master_capable() {"),
        ("level before my points", INVITE, "    if rp < 0 {", "    if rp < 0 && t.master_capable() {"),
        ("refused without a text", INVITE, "        notice::defined(ctx, req, TID_GAME_TS_NOTLEVEL, Vec::new());\n", ""),
    ]),
    # the actor's own verb
    "campus_verb": ("campus", "invite_verb_tells_a_refusal_from_another_text", [
        ("any text refuses", VERB, "u32::try_from(t.tid) == Ok(*tid)", "u32::try_from(t.tid) == Ok(*tid) || true"),
        ("no text refuses", VERB, "u32::try_from(t.tid) == Ok(*tid)", "u32::try_from(t.tid) == Ok(*tid) && false"),
        ("only the first text counts", VERB, "            ev.iter().find_map(|e| match &e.msg {\n                Msg::DefinedText(t) => refusals",
         "            ev.iter().find(|e| matches!(e.msg, Msg::DefinedText(_))).and_then(|e| match &e.msg {\n                Msg::DefinedText(t) => refusals"),
    ]),
}
