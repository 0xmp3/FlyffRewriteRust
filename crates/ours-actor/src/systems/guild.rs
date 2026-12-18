//! Guilds, the guild house and the guild war (test plan items 13 and 33; v15 `__GUILD_HOUSE`, the small house only):
//! invite, accept, leave or kick, ranks, classes, authority, a new master, the first name, the logo, dissolving,
//! contributions, the guild bank, the guild house (buy, enter, go out, its furniture and upkeep packets) and the war
//! (declare, accept, surrender, truce). Retail `WORLDSERVER/DPSrvr.cpp` (`InviteCompany`, `OnGuildContribution`, the
//! guild bank), `CORESERVER/DPCacheSrvr.cpp` (members, ranks, authority, the war), `_Common/GuildHouse.cpp`; upstream
//! `flyff-game/src/social/guild` (`war/` for the war), `event/guild_house`.
//!
//! Every request is one [`exchange`]: it sends and collects what came back for a few quiet ticks (`texts`, `events`);
//! a refusal is a `DefinedText`, many successes are silent for the sender. Ids are **character ids** (`id_player`,
//! the inviter), except `invite`'s target (an object id), the bank's / bag's storage ids and the war's guild ids.
//! Reading the guild: [`of`] and [`detail`] (upstream's read-only admin queries, answered in the next tick).

use crate::actor::Actor;
use crate::report::{Failure, Report};
use crate::systems::exchange;
use crate::verbs::{Arg, Kind, Registry, Verb, args};
use flyff_common::{CharacterId, GuildId};
use flyff_game::admin::queries::guilds::{GuildDetail, GuildFilter};
use flyff_game::admin::{AdminQuery, AdminQueryResult};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as Out;

/// The quiet ticks after a guild request.
const QUIET: u32 = 4;

/// `GuildInviteReq{target_obj}`: invites the player object `target_obj` (the target gets `GuildInviteNtf`).
pub fn invite(a: &mut Actor<'_>, target_obj: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.invite",
        Out::GuildInviteReq(pb::GuildInviteReq { target_obj }),
        QUIET,
    )
}

/// `AddGuildMemberReq{inviter}`: accepts the invite of the character `inviter`.
pub fn accept(a: &mut Actor<'_>, inviter: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.accept",
        Out::AddGuildMemberReq(pb::AddGuildMemberReq { inviter }),
        QUIET,
    )
}

/// `RemoveGuildMemberReq{id_player}`: the actor's own id leaves, another id kicks that member.
pub fn remove(a: &mut Actor<'_>, id_player: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.remove",
        Out::RemoveGuildMemberReq(pb::RemoveGuildMemberReq { id_player }),
        QUIET,
    )
}

/// `GuildMemberLevelReq{id_player, rank}`: sets a member's rank (0 master .. 4 rookie).
pub fn member_level(a: &mut Actor<'_>, id_player: u32, rank: i32) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.member_level",
        Out::GuildMemberLevelReq(pb::GuildMemberLevelReq { id_player, rank }),
        QUIET,
    )
}

/// `GuildAuthorityReq{power[5]}`: the power bits per rank (master .. rookie).
pub fn authority(a: &mut Actor<'_>, power: [u32; 5]) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.authority",
        Out::GuildAuthorityReq(pb::GuildAuthorityReq {
            power: power.to_vec(),
        }),
        QUIET,
    )
}

/// `GuildSetNameReq{name}`: the master names an unnamed guild.
pub fn set_name(a: &mut Actor<'_>, name: &str) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.set_name",
        Out::GuildSetNameReq(pb::GuildSetNameReq {
            name: name.to_owned(),
        }),
        QUIET,
    )
}

/// `GuildContributionReq{gold, item_flag}`: gives penya (`gold > 0`), else with `items` every gem in the bag.
pub fn contribute(a: &mut Actor<'_>, gold: i32, items: bool) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.contribute",
        Out::GuildContributionReq(pb::GuildContributionReq {
            gold,
            item_flag: items,
        }),
        QUIET,
    )
}

/// `GuildBankWndReq`: opens the guild bank window (`GuildBankWndNtf`).
pub fn bank_open(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.bank_open",
        Out::GuildBankWndReq(pb::GuildBankWndReq {}),
        QUIET,
    )
}

/// `PutItemGuildBankReq{obj_id, count, mode 1}`: puts `count` of the held item (storage id) into the guild bank.
pub fn bank_put(a: &mut Actor<'_>, obj_id: u32, count: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.bank_put",
        Out::PutItemGuildBankReq(pb::PutItemGuildBankReq {
            obj_id,
            count,
            mode: 1,
        }),
        QUIET,
    )
}

/// `GetItemGuildBankReq`: `mode` 1 takes `count` of the bank's item `obj_id`, `mode` 0 takes `count` penya.
pub fn bank_get(a: &mut Actor<'_>, obj_id: u32, count: u32, mode: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.bank_get",
        Out::GetItemGuildBankReq(pb::GetItemGuildBankReq {
            obj_id,
            count_or_gold: count,
            mode,
        }),
        QUIET,
    )
}

/// `GuildHouseBuy`.
pub fn house_buy(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.house_buy",
        Out::GuildHouseBuy(pb::GuildHouseBuy {}),
        QUIET,
    )
}

/// `GuildHouseEnter` (the NPC menu; a `MMI_GUILDHOUSE_ENTER` NPC must be near).
pub fn house_enter(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.house_enter",
        Out::GuildHouseEnter(pb::GuildHouseEnter {}),
        QUIET,
    )
}

/// `GuildHouseGoOut`.
pub fn house_go_out(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.house_go_out",
        Out::GuildHouseGoOut(pb::GuildHouseGoOut {}),
        QUIET,
    )
}

/// `GuildHousePacketReq{op, index, info}`: 2 SETUP, 3 REMOVE, 4 RESET, 6 UPKEEP (`info.item_id` = the days).
pub fn house_packet(
    a: &mut Actor<'_>,
    op: i32,
    index: i32,
    info: pb::GhFntrInfo,
) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.house_packet",
        Out::GuildHousePacketReq(pb::GuildHousePacketReq {
            op,
            index,
            info: Some(info),
        }),
        QUIET,
    )
}

/// `DestroyGuildReq`: the master dissolves the guild.
pub fn destroy(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.destroy",
        Out::DestroyGuildReq(pb::DestroyGuildReq {}),
        QUIET,
    )
}

/// `GuildClassReq{up, id_player}`: raises (`up`) or lowers a member's class within the rank.
pub fn class(a: &mut Actor<'_>, id_player: u32, up: bool) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.class",
        Out::GuildClassReq(pb::GuildClassReq { up, id_player }),
        QUIET,
    )
}

/// `ChgMasterReq{new_master}`: the master hands the guild to the member `new_master` (a character id).
pub fn change_master(a: &mut Actor<'_>, new_master: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.change_master",
        Out::ChgMasterReq(pb::ChgMasterReq { new_master }),
        QUIET,
    )
}

/// `GuildLogoReq{logo}`: the master sets the guild logo.
pub fn logo(a: &mut Actor<'_>, logo: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.logo",
        Out::GuildLogoReq(pb::GuildLogoReq { logo }),
        QUIET,
    )
}

/// `DeclGuildWarReq{target_name}`: the master declares war on the guild named `target` (its master gets
/// `DeclGuildWarNtf`; the declarer hears nothing on success).
pub fn war_declare(a: &mut Actor<'_>, target: &str) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.war_declare",
        Out::DeclGuildWarReq(pb::DeclGuildWarReq {
            target_name: target.to_owned(),
        }),
        QUIET,
    )
}

/// `AcptGuildWarReq{id_decl_guild}`: the master accepts the declaration of the guild `decl_guild` (everybody gets
/// `AcptGuildWarNtf`, the members' neighbours `SetWar`).
pub fn war_accept(a: &mut Actor<'_>, decl_guild: u32) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.war_accept",
        Out::AcptGuildWarReq(pb::AcptGuildWarReq {
            id_decl_guild: decl_guild,
        }),
        QUIET,
    )
}

/// `SurrenderReq`: the actor gives up the war of its guild (`SurrenderNtf` to both guilds).
pub fn war_surrender(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.war_surrender",
        Out::SurrenderReq(pb::SurrenderReq {}),
        QUIET,
    )
}

/// `QueryTruceReq`: the master proposes a truce (the enemy master gets `QueryTruceNtf`).
pub fn war_query_truce(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.war_query_truce",
        Out::QueryTruceReq(pb::QueryTruceReq {}),
        QUIET,
    )
}

/// `AcptTruce`: the master accepts the enemy master's truce (the war ends as `WR_TRUCE`).
pub fn war_accept_truce(a: &mut Actor<'_>) -> Result<Report, Failure> {
    exchange(
        a,
        "guild.war_accept_truce",
        Out::AcptTruce(pb::AcptTruce {}),
        QUIET,
    )
}

/// The guild of character `c`, if any (upstream's `GuildList` filtered by member).
pub fn of(a: &mut Actor<'_>, c: u32) -> Result<Option<GuildId>, Failure> {
    let f = GuildFilter {
        member: Some(CharacterId(c)),
        ..GuildFilter::default()
    };
    match a.query(AdminQuery::GuildList(f))? {
        AdminQueryResult::Guilds(rows) => Ok(rows.first().map(|r| r.id)),
        other => Err(a.failure("guild.of", format!("{other:?}"))),
    }
}

/// Upstream's `GuildDetail` of guild `g` (level, pool, roster, powers, bank, house).
pub fn detail(a: &mut Actor<'_>, g: GuildId) -> Result<GuildDetail, Failure> {
    match a.query(AdminQuery::GuildDetail(g))? {
        AdminQueryResult::Guild(d) => Ok(*d),
        other => Err(a.failure("guild.detail", format!("{}: {other:?}", g.0))),
    }
}

/// Registers the guild verbs.
pub fn register(r: &mut Registry) {
    r.register(Verb {
        name: "guild.invite",
        help: "invites a player object into the actor's guild",
        args: const { &[Arg::req("target", Kind::Num, "the player's object id")] },
        run: |a, v| {
            let t = args::u32(a, v, "guild.invite", "target")?;
            invite(a, t)
        },
    });
    r.register(Verb {
        name: "guild.accept",
        help: "accepts the guild invite of a character",
        args: const { &[Arg::req("inviter", Kind::Num, "the inviter's character id")] },
        run: |a, v| {
            let i = args::u32(a, v, "guild.accept", "inviter")?;
            accept(a, i)
        },
    });
    r.register(Verb {
        name: "guild.remove",
        help: "leaves the guild (own id) or kicks a member (master)",
        args: const { &[Arg::req("player", Kind::Num, "a character id")] },
        run: |a, v| {
            let p = args::u32(a, v, "guild.remove", "player")?;
            remove(a, p)
        },
    });
    r.register(Verb {
        name: "guild.contribute",
        help: "gives penya to the guild (gold > 0), else every gem in the bag",
        args: const { &[Arg::req("gold", Kind::Num, "penya; 0 = the gems")] },
        run: |a, v| {
            let g = args::u32(a, v, "guild.contribute", "gold")?;
            contribute(a, i32::try_from(g).unwrap_or(i32::MAX), g == 0)
        },
    });
    r.register(Verb {
        name: "guild.member_level",
        help: "sets a member's rank (0 master .. 4 rookie)",
        args: const {
            &[
                Arg::req("player", Kind::Num, "the member's character id"),
                Arg::req("rank", Kind::Num, "0..4"),
            ]
        },
        run: |a, v| {
            let p = args::u32(a, v, "guild.member_level", "player")?;
            let r = args::u32(a, v, "guild.member_level", "rank")?;
            member_level(a, p, i32::try_from(r).unwrap_or(i32::MAX))
        },
    });
    r.register(Verb {
        name: "guild.set_name",
        help: "the master names an unnamed guild",
        args: const { &[Arg::req("name", Kind::Str, "the guild name")] },
        run: |a, v| {
            let n = args::str(a, v, "guild.set_name", "name")?.to_owned();
            set_name(a, &n)
        },
    });
    r.register(Verb {
        name: "guild.bank_open",
        help: "opens the guild bank window",
        args: &[],
        run: |a, _| bank_open(a),
    });
    r.register(Verb {
        name: "guild.bank_put",
        help: "puts a held item (storage id) into the guild bank (at a guild banker)",
        args: const {
            &[
                Arg::req("item", Kind::Num, "the storage id"),
                Arg::req("count", Kind::Num, "how many"),
            ]
        },
        run: |a, v| {
            let i = args::u32(a, v, "guild.bank_put", "item")?;
            let c = args::u32(a, v, "guild.bank_put", "count")?;
            bank_put(a, i, c)
        },
    });
    r.register(Verb {
        name: "guild.bank_get",
        help: "takes an item (mode 1, the bank's id) or penya (mode 0) from the guild bank",
        args: const {
            &[
                Arg::req("item", Kind::Num, "the bank's storage id (0 for penya)"),
                Arg::req("count", Kind::Num, "how many, or the penya"),
                Arg::req("mode", Kind::Num, "1 item, 0 penya"),
            ]
        },
        run: |a, v| {
            let i = args::u32(a, v, "guild.bank_get", "item")?;
            let c = args::u32(a, v, "guild.bank_get", "count")?;
            let m = args::u32(a, v, "guild.bank_get", "mode")?;
            bank_get(a, i, c, m)
        },
    });
    r.register(Verb {
        name: "guild.house_buy",
        help: "buys the guild house (the master, at the guild house NPC)",
        args: &[],
        run: |a, _| house_buy(a),
    });
    r.register(Verb {
        name: "guild.house_enter",
        help: "enters the guild house (at the guild house NPC)",
        args: &[],
        run: |a, _| house_enter(a),
    });
    r.register(Verb {
        name: "guild.house_go_out",
        help: "leaves the guild house",
        args: &[],
        run: |a, _| house_go_out(a),
    });
    r.register(Verb {
        name: "guild.destroy",
        help: "the master dissolves the guild",
        args: &[],
        run: |a, _| destroy(a),
    });
    r.register(Verb {
        name: "guild.class",
        help: "raises (up 1) or lowers (up 0) a member's class within the rank",
        args: const {
            &[
                Arg::req("player", Kind::Num, "the member's character id"),
                Arg::req("up", Kind::Num, "1 raise, 0 lower"),
            ]
        },
        run: |a, v| {
            let p = args::u32(a, v, "guild.class", "player")?;
            let up = args::u32(a, v, "guild.class", "up")?;
            class(a, p, up != 0)
        },
    });
    r.register(Verb {
        name: "guild.change_master",
        help: "the master hands the guild to a member",
        args: const {
            &[Arg::req(
                "player",
                Kind::Num,
                "the new master's character id",
            )]
        },
        run: |a, v| {
            let p = args::u32(a, v, "guild.change_master", "player")?;
            change_master(a, p)
        },
    });
    r.register(Verb {
        name: "guild.logo",
        help: "the master sets the guild logo (guild level 2+)",
        args: const { &[Arg::req("logo", Kind::Num, "the logo number")] },
        run: |a, v| {
            let l = args::u32(a, v, "guild.logo", "logo")?;
            logo(a, l)
        },
    });
    r.register(Verb {
        name: "guild.war_declare",
        help: "the master declares war on a guild by name",
        args: const { &[Arg::req("guild", Kind::Str, "the target guild's name")] },
        run: |a, v| {
            let n = args::str(a, v, "guild.war_declare", "guild")?.to_owned();
            war_declare(a, &n)
        },
    });
    r.register(Verb {
        name: "guild.war_accept",
        help: "the master accepts a war declaration",
        args: const { &[Arg::req("guild", Kind::Num, "the declaring guild's id")] },
        run: |a, v| {
            let g = args::u32(a, v, "guild.war_accept", "guild")?;
            war_accept(a, g)
        },
    });
    r.register(Verb {
        name: "guild.war_surrender",
        help: "gives up the guild's war",
        args: &[],
        run: |a, _| war_surrender(a),
    });
    r.register(Verb {
        name: "guild.war_query_truce",
        help: "the master proposes a truce to the enemy master",
        args: &[],
        run: |a, _| war_query_truce(a),
    });
    r.register(Verb {
        name: "guild.war_accept_truce",
        help: "the master accepts the enemy master's truce",
        args: &[],
        run: |a, _| war_accept_truce(a),
    });
}
