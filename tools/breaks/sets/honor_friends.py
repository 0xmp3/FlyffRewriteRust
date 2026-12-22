"""Break sets for crates/ours-actor/tests/honor_friends.rs (format: ../README.md)."""
from paths import G

SETS = {
    # from the tier-2 wider review (#71, issue #106); was `social_d` in its scratch driver
    "honor_title": ("honor_friends", "the_str_title_by_its_counter", [
        ("title taken one early", G + "social/honor/mod.rs", "        if count_of(social, title) < need {", "        if count_of(social, title) + 1 < need {"),
        ("minus one does not clear", G + "social/honor/mod.rs", "    if id == -1 {\n        social.honor = None;", "    if id == -1 {\n        social.honor = social.honor;"),
        # since #103
        ("the clear told to the player alone", G + "social/honor/mod.rs", "    if id == -1 {\n        social.honor = None;", "    if id == -1 {\n        social.honor = None;\n        if let Some(sid) = ctx.session_of(who) {\n            ctx.outbox.to_session(sid, who.0.0, pb::HonorChangeAck { id });\n        }\n        return;"),
        ("the title missing at first sight", G + "mover/wire.rs", "        honor: p.social.honor.unwrap_or(-1),", "        honor: -1,"),
    ]),
}
