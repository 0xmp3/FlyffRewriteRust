//! What a bot knows about the game data and how it fetches it (Plan/60 §11.1 `assets.rs`, WP-TEST-09/29): the same
//! HTTP resources the browser uses (`/api/bootstrap`, `/data/*` bundles, the `/gen` collision chunks, the motion table
//! and the model bounds), decoded with the shared `flyff-sim`.
//!
//! [`BotShared`] is the process-wide part: one `Arc` for every bot of a run, so that the collision chunk of a land, the
//! motion table and the bounds table are fetched at most once per process (the `ChunkCache` of WP-TEST-29, "50 bots
//! fetch each chunk at most once"). A bot built without a shared value gets a private one, i.e. its own copy of
//! everything (the per-bot variant of WP-TEST-09).

use crate::bot::transport::http_get;
use anyhow::{Context, Result, bail, ensure};
use flyff_common::defs::world::WI_WORLD_MINIROOM;
use flyff_sim::bounds::ModelBounds;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::{Mutex, OnceCell};

/// Edge length of a land in cells (`LAND_UNITS` of the web streamer).
pub const LAND_UNITS: u32 = 128;
/// `OT_MOVER` of the model tables.
pub const OT_MOVER: u32 = 5;

/// One world of the `worlds` bundle joined with the asset manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldInfo {
    /// World id (`WI_WORLD_*`).
    pub id: u32,
    /// Lower-case folder (`wdmadrigal`).
    pub folder: String,
    /// Meters per unit.
    pub mpu: u32,
    /// Lands (width, height).
    pub lands: (u32, u32),
    /// `.wld` fly flag.
    pub fly: bool,
    /// `WI_WORLD_MINIROOM`.
    pub housing: bool,
}

impl WorldInfo {
    /// The six words of `ClientSim::set_world`.
    pub fn sim_desc(&self) -> [f32; 6] {
        [
            self.id as f32,
            self.mpu as f32,
            self.lands.0 as f32,
            self.lands.1 as f32,
            f32::from(u8::from(self.fly)),
            f32::from(u8::from(self.housing)),
        ]
    }

    /// Edge length of a land in world units.
    pub fn land_edge(&self) -> f32 {
        (LAND_UNITS * self.mpu) as f32
    }

    /// The land `(x, z)` of a position (`floor(pos / edge)`, not clamped).
    pub fn land_of(&self, x: f32, z: f32) -> (i64, i64) {
        let e = self.land_edge();
        ((x / e).floor() as i64, (z / e).floor() as i64) // BOUNDS: coordinates are far below 2^31 lands
    }

    /// The window radius of the web streamer: `max(1, floor(512 / (128 * mpu)))`.
    pub fn window_radius(&self) -> i64 {
        i64::from((512 / (LAND_UNITS * self.mpu.max(1))).max(1))
    }

    /// The lands of the `(2r+1)^2` window around `(x, z)` that exist in this world.
    pub fn window(&self, x: f32, z: f32) -> Vec<(u32, u32)> {
        let (cx, cz) = self.land_of(x, z);
        let r = self.window_radius();
        let mut out = Vec::new();
        for lz in (cz - r)..=(cz + r) {
            for lx in (cx - r)..=(cx + r) {
                if lx >= 0
                    && lz >= 0
                    && lx < i64::from(self.lands.0)
                    && lz < i64::from(self.lands.1)
                {
                    out.push((lx as u32, lz as u32)); // BOUNDS: range checked above
                }
            }
        }
        out
    }
}

/// The columns of a `{columns, rows}` bundle table.
#[derive(Clone, Debug, Default)]
pub struct Table {
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
}

impl Table {
    /// Parses `{ "columns": [..], "rows": [[..], ..] }`.
    pub fn parse(v: &Value) -> Result<Table> {
        let columns = v["columns"]
            .as_array()
            .context("a table without columns")?
            .iter()
            .map(|c| c.as_str().unwrap_or_default().to_owned())
            .collect();
        let rows = v["rows"]
            .as_array()
            .context("a table without rows")?
            .iter()
            .map(|r| r.as_array().cloned().unwrap_or_default())
            .collect();
        Ok(Table { columns, rows })
    }

    /// The index of a column.
    pub fn col(&self, name: &str) -> Result<usize> {
        self.columns
            .iter()
            .position(|c| c == name)
            .with_context(|| format!("no column {name:?}"))
    }

    /// The rows.
    pub fn rows(&self) -> &[Vec<Value>] {
        &self.rows
    }
}

/// The columns of a mover prop the bot needs for `SET_PARAMS` (`web/src/game/world/params.ts`).
#[derive(Clone, Debug, PartialEq)]
pub struct MoverRow {
    /// `MI_*`.
    pub id: u32,
    /// `AII_*`.
    pub ai: u32,
    /// `fSpeed`.
    pub speed: f32,
    /// `frame` (`-1` is read as `1`).
    pub frame: f32,
    /// Level.
    pub level: u32,
    /// `RANK_*`.
    pub class: u32,
    /// `flying`.
    pub flying: u32,
    /// `bKillable`.
    pub killable: bool,
    /// `IF_PARTS`: a humanoid assembled from parts.
    pub if_parts: bool,
    /// The model `.o3d` of the prop (`None` for part-assembled movers).
    pub file: Option<String>,
}

/// The columns of a skill prop the bot needs (`skills` bundle, `propSkill`): what the own cast plays (`UseSkillNtf`, as the
/// browser's `features/skills` does).
#[derive(Clone, Debug, PartialEq)]
pub struct SkillRow {
    /// `SI_*`.
    pub id: u32,
    /// `dwSkillType` (`KT_MAGIC`, `KT_SKILL`).
    pub skill_type: u32,
    /// `dwUseMotion`.
    pub use_motion: u32,
    /// `dwSubDefine`: the first `propSkillAdd` row.
    pub sub_define: u32,
    /// `dwReSkill1/2` with `dwReSkillLevel1/2`: the skills (and their levels) this one needs first (`NULL_ID` or 0: none).
    pub needs: [(u32, u32); 2],
    /// `(dwReferTarget, dwReferStat, dwReferValue)` 1 and 2: what the caster's stats add (`RT_HEAL`: to a heal; `NULL_ID`: none).
    pub refer: [(u32, u32, u32); 2],
}

/// The columns of an item prop the bot needs (`items` bundle): the stack cap and the equipment part for the
/// [`crate::bot::items::ItemMirror`], the kinds and the requirements for choosing what to equip.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemRow {
    /// `ItemProp` id.
    pub id: u32,
    /// The display name.
    pub name: String,
    /// `dwPackMax`.
    pub pack_max: u32,
    /// `dwParts` (`None`: not wearable).
    pub parts: Option<u32>,
    /// `dwItemKind1`.
    pub kind1: u32,
    /// `dwItemKind2`.
    pub kind2: u32,
    /// `dwItemKind3`.
    pub kind3: u32,
    /// `dwItemJob` (`None`: any job).
    pub job: Option<u32>,
    /// `dwLimitLevel1` (`None`: no level limit).
    pub limit_level: Option<u32>,
    /// `dwItemSex`: 0 male, 1 female, `u32::MAX` either.
    pub sex: u32,
    /// `dwAbilityMin` (the attack / defence minimum of gear).
    pub ability_min: u32,
    /// `dwHanded` of a weapon (`HD_ONE`, `HD_TWO`; `None`: not given).
    pub handed: Option<u32>,
    /// `dwCost`, the base price (`u32::MAX` = `NULL_ID`: the item cannot be priced).
    pub cost: u32,
    /// The first `dwDestParam` and its `nAdjParamVal` (`u32::MAX`, 0: none): a jewel's stat (the playerbots' kit, session 44).
    pub dst1: (u32, i32),
    /// `dwItemRare` (200: a rare with bonus lines, the set items and the Guardian .. Legendary Golden weapons; else mostly the level).
    pub rare: u32,
    /// The HP a food or potion restores (`adj_param_val[0]` when `dest_param[0]` is `DST_HP`), else 0.
    pub hp_recovery: i32,
    /// MP restored on use (the first `dest_param` is `DST_MP`: refreshers); 0 for the rest.
    pub mp_recovery: i32,
    /// FP restored on use (`DST_FP`: vital drinks); 0 for the rest.
    pub fp_recovery: i32,
    /// `fFlightSpeed` (a ride).
    pub flight_speed: f32,
    /// `fFlightLRAngle`.
    pub flight_lr_angle: f32,
    /// `fFlightTBAngle`.
    pub flight_tb_angle: f32,
    /// `dwUseMotion` (the base of the fly motions).
    pub use_motion: u32,
    /// `dwFFuelReMax`.
    pub f_fuel_re_max: i32,
    /// `dwSkillReady` of a usable item: its cooldown in milliseconds (food 2,500, pills 10,000; 0: none).
    pub skill_ready: u32,
}

/// Counters of the shared fetches.
#[derive(Debug, Default)]
pub struct FetchStats {
    /// `/gen` collision chunk requests that went to the server.
    pub chunk_requests: AtomicU64,
    /// Chunk lookups answered from the cache.
    pub chunk_hits: AtomicU64,
    /// Bytes downloaded for chunks.
    pub chunk_bytes: AtomicU64,
}

type ChunkCell = Arc<OnceCell<std::result::Result<Arc<Vec<u8>>, String>>>;

/// Everything bots share (see the module docs).
pub struct BotShared {
    /// The server's HTTP address.
    pub addr: SocketAddr,
    /// `GET /api/bootstrap`.
    pub bootstrap: Value,
    /// `auth.legacy_md5_salt`.
    pub salt: String,
    /// The web build id (`Hello.client_build`).
    pub build_id: String,
    /// `PROTO_HASH` of the server.
    pub proto_hash: String,
    /// The asset manifest (`gen.collision[folder]` fingerprints, `worlds`).
    pub manifest: Value,
    worlds: BTreeMap<u32, WorldInfo>,
    movers: BTreeMap<u32, MoverRow>,
    items: BTreeMap<u32, ItemRow>,
    skills: BTreeMap<u32, SkillRow>,
    /// `propSkillAdd` (`skills.levels`): `nSkillCount` by row id.
    skill_counts: BTreeMap<u32, i32>,
    /// The cool-down (ms) of each `propSkillAdd` row (`dwCooldown`, defaulted to the skill's `dwSkillReady`): the server refuses a
    /// cast within it (step 16).
    skill_cooldowns: BTreeMap<u32, u32>,
    /// The HP a `propSkillAdd` row restores before the caster's stats (`nAdjParamVal1` of a row whose `dwDestParam1` is `DST_HP`):
    /// Heal's base by level.
    skill_heals: BTreeMap<u32, u32>,
    /// Each job's `factor_max_hp` (`propJob`, the `tables` bundle's `jobs`): another player's maximum HP
    /// ([`super::Bot::max_hp_of`]).
    job_hp_factors: BTreeMap<u32, f32>,
    /// The motion table (`FLMT`).
    pub motion_table: Arc<Vec<u8>>,
    /// The decoded motion table (clip lengths and hit frames).
    pub motions: Arc<flyff_sim::anim::motion_table::MotionTable>,
    /// The model-bounds table (`FLMB`).
    pub bounds_bytes: Arc<Vec<u8>>,
    /// The decoded bounds table (entry lookup by path).
    pub bounds: Arc<ModelBounds>,
    chunks: Mutex<HashMap<String, ChunkCell>>,
    /// Fetch counters.
    pub stats: FetchStats,
}

async fn get_ok(addr: SocketAddr, path: &str) -> Result<Vec<u8>> {
    let r = http_get(addr, path).await?;
    ensure!(r.status == 200, "GET {path}: HTTP {}", r.status);
    Ok(r.body)
}

async fn get_json(addr: SocketAddr, path: &str) -> Result<Value> {
    let body = get_ok(addr, path).await?;
    serde_json::from_slice(&body).with_context(|| format!("GET {path}: not JSON"))
}

fn f32_of(v: &Value) -> f32 {
    v.as_f64().unwrap_or(0.0) as f32 // BOUNDS: table floats are single precision in the source
}

fn u32_of(v: &Value) -> u32 {
    v.as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0)
}

impl BotShared {
    /// Fetches the bootstrap, the manifests, the `worlds`, `movers` and `models` bundles, the motion table and the
    /// model bounds from the server at `addr`.
    pub async fn load(addr: SocketAddr) -> Result<Arc<BotShared>> {
        let bootstrap = get_json(addr, "/api/bootstrap").await?;
        let salt = bootstrap["auth"]["md5_salt"]
            .as_str()
            .context("bootstrap: no auth.md5_salt")?
            .to_owned();
        let build_id = bootstrap["build_id"]
            .as_str()
            .context("bootstrap: no build_id")?
            .to_owned();
        let proto_hash = bootstrap["proto_hash"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let bundle_manifest = get_json(
            addr,
            bootstrap["bundle_manifest_url"]
                .as_str()
                .context("bootstrap: no bundle_manifest_url")?,
        )
        .await?;
        let manifest = get_json(
            addr,
            bootstrap["asset_manifest_url"]
                .as_str()
                .context("bootstrap: no asset_manifest_url")?,
        )
        .await?;
        let bundle = |name: &str| -> Result<String> {
            Ok(bundle_manifest["bundles"][name]["url"]
                .as_str()
                .with_context(|| format!("no bundle {name:?}"))?
                .to_owned())
        };
        let (worlds_url, movers_url, models_url, items_url, skills_url, tables_url) = (
            bundle("worlds")?,
            bundle("movers")?,
            bundle("models")?,
            bundle("items")?,
            bundle("skills")?,
            bundle("tables")?,
        );
        let (worlds_doc, movers_doc, models_doc, items_doc, skills_doc, tables_doc) = tokio::try_join!(
            get_json(addr, &worlds_url),
            get_json(addr, &movers_url),
            get_json(addr, &models_url),
            get_json(addr, &items_url),
            get_json(addr, &skills_url),
            get_json(addr, &tables_url),
        )?;
        let job_hp_factors = tables_doc["data"]["jobs"]
            .as_array()
            .map(|jobs| {
                jobs.iter()
                    .map(|j| (u32_of(&j["id"]), f32_of(&j["prop"]["factor_max_hp"])))
                    .collect()
            })
            .unwrap_or_default();
        let (skills, skill_counts, skill_cooldowns, skill_heals) =
            parse_skills(&skills_doc["data"])?;
        let worlds = parse_worlds(&worlds_doc["data"], &manifest)?;
        let movers = parse_movers(&movers_doc["data"], &models_doc["data"])?;
        let items = parse_items(&items_doc["data"])?;
        let gen_fp = |kind: &str| -> Result<String> {
            Ok(manifest["gen"][kind]
                .as_str()
                .with_context(|| format!("manifest: no gen.{kind}"))?
                .to_owned())
        };
        let motion_path = format!("/gen/motion-table/{}/all.bin", gen_fp("motion-table")?);
        let bounds_path = format!("/gen/model-bounds/{}/all.bin", gen_fp("model-bounds")?);
        let (motion_table, bounds_bytes) =
            tokio::try_join!(get_ok(addr, &motion_path), get_ok(addr, &bounds_path))?;
        let bounds = ModelBounds::decode(&bounds_bytes)
            .map_err(|e| anyhow::anyhow!("decode the model bounds: {e}"))?;
        let motions = flyff_sim::anim::motion_table::MotionTable::decode(&motion_table)
            .map_err(|e| anyhow::anyhow!("decode the motion table: {e}"))?;
        Ok(Arc::new(BotShared {
            addr,
            bootstrap,
            salt,
            build_id,
            proto_hash,
            manifest,
            worlds,
            movers,
            items,
            skills,
            skill_counts,
            skill_cooldowns,
            skill_heals,
            job_hp_factors,
            motion_table: Arc::new(motion_table),
            motions: Arc::new(motions),
            bounds_bytes: Arc::new(bounds_bytes),
            bounds: Arc::new(bounds),
            chunks: Mutex::new(HashMap::new()),
            stats: FetchStats::default(),
        }))
    }

    /// Job `job`'s `factor_max_hp`, when the data has it.
    pub fn job_hp_factor(&self, job: u32) -> Option<f32> {
        self.job_hp_factors.get(&job).copied()
    }

    /// The world with id `id`.
    pub fn world(&self, id: u32) -> Option<&WorldInfo> {
        self.worlds.get(&id)
    }

    /// The mover prop `id`.
    pub fn mover(&self, id: u32) -> Option<&MoverRow> {
        self.movers.get(&id)
    }

    /// The item prop `id`.
    pub fn item(&self, id: u32) -> Option<&ItemRow> {
        self.items.get(&id)
    }

    /// The skill prop `id`.
    pub fn skill(&self, id: u32) -> Option<&SkillRow> {
        self.skills.get(&id)
    }

    /// `nSkillCount` of skill `id` at `level` (`prj.GetAddSkillProp(sub_define, level)`; the row index rule of the browser's
    /// `addSkillIndex`: `sub_define + max(level, 1) - 1`, raised by 5 below 5, a KEEP-QUIRK); 0 when unknown.
    pub fn skill_count(&self, id: u32, level: u32) -> i32 {
        self.add_row(id, level)
            .and_then(|idx| self.skill_counts.get(&idx).copied())
            .unwrap_or(0)
    }

    /// The cool-down of skill `id` at `level` in milliseconds (0: none), the row of [`BotShared::skill_count`].
    pub fn skill_cooldown_ms(&self, id: u32, level: u32) -> u32 {
        self.add_row(id, level)
            .and_then(|idx| self.skill_cooldowns.get(&idx).copied())
            .filter(|ms| *ms != u32::MAX)
            .unwrap_or(0)
    }

    /// The HP skill `id` at `level` restores when a caster of intelligence `int` casts it (`ApplyParam`'s `DST_HP` branch: the
    /// row's `nAdjParamVal1` plus the `RT_HEAL` refer terms, [`flyff_rules::buff::refer_term`]; only INT counted); `None` for a
    /// skill that heals nothing.
    pub fn heal_size(&self, id: u32, level: u32, int: i32) -> Option<u32> {
        use flyff_common::defs::attribute::{DST_INT, RT_HEAL};
        let base = self
            .add_row(id, level)
            .and_then(|i| self.skill_heals.get(&i))?;
        let s = self.skills.get(&id)?;
        let int = u32::try_from(int).unwrap_or(0);
        let refer: u32 = s
            .refer
            .iter()
            .filter(|(target, stat, _)| *target == RT_HEAL && *stat == DST_INT)
            .map(|(_, _, value)| flyff_rules::buff::refer_term(*value, int, level))
            .sum();
        Some(base.saturating_add(refer))
    }

    /// The `propSkillAdd` row of skill `id` at `level` (the browser's `addSkillIndex`).
    fn add_row(&self, id: u32, level: u32) -> Option<u32> {
        let s = self.skills.get(&id)?;
        let mut idx = s.sub_define.saturating_add(level.max(1)) - 1;
        if idx < 5 {
            idx += 5;
        }
        Some(idx)
    }

    /// Every item prop.
    pub fn items(&self) -> impl Iterator<Item = &ItemRow> {
        self.items.values()
    }

    /// Item props loaded.
    pub fn item_count(&self) -> usize {
        self.items.len()
    }

    /// The frames of the clip of motion `mti` of mover model `index` that carry a hit (`MA_HIT`), with the clip length: `(frames,
    /// [exact hit frame])`. `None` for an unknown model or motion.
    pub fn hit_frames(&self, index: u32, mti: u32) -> Option<(u32, Vec<f32>)> {
        use flyff_sim::anim::motion_table::ModelKey;
        let id = self.motions.resolve(ModelKey::new(OT_MOVER, index), mti)?;
        let clip = self.motions.clip(id)?;
        let hits = clip
            .attrs
            .iter()
            .filter(|a| a.flags & 1 != 0)
            .map(|a| a.frame)
            .collect();
        Some((clip.frames, hits))
    }

    /// The collision chunk of land `(lx, lz)` of `folder`, fetched once per process.
    pub async fn chunk(&self, folder: &str, lx: u32, lz: u32) -> Result<Arc<Vec<u8>>> {
        let key = format!("{folder}/{lx}-{lz}");
        let cell = {
            let mut map = self.chunks.lock().await;
            Arc::clone(map.entry(key.clone()).or_default())
        };
        if cell.initialized() {
            self.stats.chunk_hits.fetch_add(1, Ordering::Relaxed);
        }
        let result = cell
            .get_or_init(|| async {
                self.stats.chunk_requests.fetch_add(1, Ordering::Relaxed);
                let fp = self.manifest["gen"]["collision"][folder]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("manifest: no collision partition for {folder:?}"))?;
                let path = format!("/gen/collision/{fp}/{folder}/{lx}-{lz}.bin");
                match get_ok(self.addr, &path).await {
                    Ok(b) => {
                        self.stats
                            .chunk_bytes
                            .fetch_add(b.len() as u64, Ordering::Relaxed);
                        Ok(Arc::new(b))
                    }
                    Err(e) => Err(format!("{e:#}")),
                }
            })
            .await;
        match result {
            Ok(b) => Ok(Arc::clone(b)),
            Err(e) => bail!("chunk {key}: {e}"),
        }
    }

    /// Requests made and cache hits so far: `(requests, hits)`.
    pub fn chunk_counters(&self) -> (u64, u64) {
        (
            self.stats.chunk_requests.load(Ordering::Relaxed),
            self.stats.chunk_hits.load(Ordering::Relaxed),
        )
    }
}

fn parse_worlds(doc: &Value, manifest: &Value) -> Result<BTreeMap<u32, WorldInfo>> {
    let mut out = BTreeMap::new();
    for w in doc["worlds"]
        .as_array()
        .context("worlds bundle: no worlds")?
    {
        let id = u32_of(&w["id"]);
        let folder = w["folder"].as_str().unwrap_or_default().to_lowercase();
        let settings = &doc["folders"][&folder]["settings"];
        let entry = &manifest["worlds"][&folder];
        let mpu = entry["mpu"]
            .as_u64()
            .or_else(|| settings["mpu"].as_u64())
            .and_then(|m| u32::try_from(m).ok());
        let lands = (
            entry["lands"][0]
                .as_u64()
                .or_else(|| settings["size"][0].as_u64()),
            entry["lands"][1]
                .as_u64()
                .or_else(|| settings["size"][1].as_u64()),
        );
        let (Some(mpu), (Some(lw), Some(lh))) = (mpu, lands) else {
            continue; // an unloadable world
        };
        out.insert(
            id,
            WorldInfo {
                id,
                folder,
                mpu,
                lands: (u32::try_from(lw)?, u32::try_from(lh)?),
                fly: settings["fly"].as_bool().unwrap_or(false),
                housing: id == WI_WORLD_MINIROOM,
            },
        );
    }
    Ok(out)
}

fn parse_movers(movers: &Value, models: &Value) -> Result<BTreeMap<u32, MoverRow>> {
    let table = Table::parse(&movers["movers"])?;
    let c = |n: &str| table.col(n);
    let (id, ai, speed, frame, level, class, flying, killable, if_parts) = (
        c("id")?,
        c("ai")?,
        c("speed")?,
        c("frame")?,
        c("level")?,
        c("class")?,
        c("flying")?,
        c("killable")?,
        c("if_parts")?,
    );
    let models = Table::parse(&models["types"][OT_MOVER.to_string()])?;
    let (m_index, m_file) = (models.col("index")?, models.col("file")?);
    let files: HashMap<u32, String> = models
        .rows()
        .iter()
        .filter_map(|r| Some((u32_of(r.get(m_index)?), r.get(m_file)?.as_str()?.to_owned())))
        .collect();
    let mut out = BTreeMap::new();
    for r in table.rows() {
        let g = |i: usize| r.get(i).unwrap_or(&Value::Null);
        let row = MoverRow {
            id: u32_of(g(id)),
            ai: u32_of(g(ai)),
            speed: f32_of(g(speed)),
            frame: {
                let f = f32_of(g(frame));
                if f < 0.0 || !f.is_finite() { 1.0 } else { f }
            },
            level: u32_of(g(level)),
            class: u32_of(g(class)),
            flying: u32_of(g(flying)),
            killable: u32_of(g(killable)) != 0,
            if_parts: u32_of(g(if_parts)) == 1,
            file: files.get(&u32_of(g(id))).cloned(),
        };
        out.insert(row.id, row);
    }
    Ok(out)
}

/// The `skills` bundle: the skill props and the `nSkillCount` of each `propSkillAdd` row.
#[allow(clippy::type_complexity)]
fn parse_skills(
    doc: &Value,
) -> Result<(
    BTreeMap<u32, SkillRow>,
    BTreeMap<u32, i32>,
    BTreeMap<u32, u32>,
    BTreeMap<u32, u32>,
)> {
    let table = Table::parse(&doc["skills"])?;
    let c = |n: &str| table.col(n);
    let (id, kind, motion, sub) = (
        c("id")?,
        c("skill_type")?,
        c("use_motion")?,
        c("sub_define")?,
    );
    // the prerequisites (an older bundle without them: none)
    let need_cols = [
        c("re_skill1").ok().zip(c("re_skill_level1").ok()),
        c("re_skill2").ok().zip(c("re_skill_level2").ok()),
    ];
    // what the caster's stats add (an older bundle without them: nothing)
    let refer_cols = [1, 2].map(|i| {
        let col = |n: &str| c(&format!("{n}{i}")).ok();
        col("refer_target")
            .zip(col("refer_stat"))
            .zip(col("refer_value"))
            .map(|((t, s), v)| (t, s, v))
    });
    let mut skills = BTreeMap::new();
    for r in table.rows() {
        let g = |i: usize| r.get(i).unwrap_or(&Value::Null);
        let row = SkillRow {
            id: u32_of(g(id)),
            skill_type: u32_of(g(kind)),
            use_motion: u32_of(g(motion)),
            sub_define: u32_of(g(sub)),
            needs: need_cols.map(|n| n.map_or((0, 0), |(s, l)| (u32_of(g(s)), u32_of(g(l))))),
            refer: refer_cols.map(|n| {
                n.map_or((u32::MAX, 0, 0), |(t, s, v)| {
                    (u32_of(g(t)), u32_of(g(s)), u32_of(g(v)))
                })
            }),
        };
        skills.insert(row.id, row);
    }
    let levels = Table::parse(&doc["levels"])?;
    let (lid, count) = (levels.col("id")?, levels.col("skill_count")?);
    let cool = levels.col("cooldown").ok();
    let heal_cols = levels
        .col("dest_param")
        .ok()
        .zip(levels.col("adj_param_val").ok());
    let mut counts = BTreeMap::new();
    let mut cooldowns = BTreeMap::new();
    let mut heals = BTreeMap::new();
    for r in levels.rows() {
        let g = |i: usize| r.get(i).unwrap_or(&Value::Null);
        if let Some((dest, adj)) = heal_cols
            && u32_of(&g(dest)[0]) == flyff_common::defs::attribute::DST_HP
        {
            heals.insert(u32_of(g(lid)), u32_of(&g(adj)[0]));
        }
        if let Some(c) = cool {
            cooldowns.insert(u32_of(g(lid)), u32_of(g(c)));
        }
        counts.insert(
            u32_of(g(lid)),
            g(count)
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(0),
        );
    }
    Ok((skills, counts, cooldowns, heals))
}

fn parse_items(doc: &Value) -> Result<BTreeMap<u32, ItemRow>> {
    let table = Table::parse(&doc["items"])?;
    let c = |n: &str| table.col(n);
    let (fspeed, flr, ftb, umotion, fuel_max) = (
        c("flight_speed")?,
        c("flight_lr_angle")?,
        c("flight_tb_angle")?,
        c("use_motion")?,
        c("f_fuel_re_max")?,
    );
    let (id, name, pack_max, parts, k1, k2, k3, job, lvl, amin, cost, dest, adj) = (
        c("id")?,
        c("name")?,
        c("pack_max")?,
        c("parts")?,
        c("item_kind1")?,
        c("item_kind2")?,
        c("item_kind3")?,
        c("item_job")?,
        c("limit_level1")?,
        c("ability_min")?,
        c("cost")?,
        c("dest_param")?,
        c("adj_param_val")?,
    );
    // older bundles may lack the column: either sex
    let sex_col = c("item_sex").ok();
    let handed_col = c("handed").ok();
    let rare_col = c("item_rare").ok();
    let ready_col = c("skill_ready").ok();
    // `NULL_ID` as the bundle carries it
    let opt = |v: u32| (v != u32::MAX).then_some(v);
    // the first element of an array cell
    let first = |v: &Value| v.as_array().and_then(|a| a.first().cloned());
    let mut out = BTreeMap::new();
    for r in table.rows() {
        let g = |i: usize| r.get(i).unwrap_or(&Value::Null);
        // what the first `dest_param` restores, when it is `dst`
        let restores = |dst: u32| match (
            first(g(dest)).and_then(|v| v.as_u64()),
            first(g(adj)).and_then(|v| v.as_i64()),
        ) {
            (Some(d), Some(v)) if d == u64::from(dst) => i32::try_from(v).unwrap_or(0),
            _ => 0,
        };
        let row = ItemRow {
            id: u32_of(g(id)),
            name: g(name).as_str().unwrap_or_default().to_owned(),
            pack_max: u32_of(g(pack_max)).max(1),
            parts: opt(u32_of(g(parts))),
            kind1: u32_of(g(k1)),
            kind2: u32_of(g(k2)),
            kind3: u32_of(g(k3)),
            job: opt(u32_of(g(job))),
            limit_level: opt(u32_of(g(lvl))),
            sex: sex_col.map_or(u32::MAX, |i| u32_of(g(i))),
            ability_min: u32_of(g(amin)),
            handed: handed_col.and_then(|i| opt(u32_of(g(i)))),
            cost: u32_of(g(cost)),
            dst1: (
                first(g(dest))
                    .and_then(|v| v.as_u64())
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(u32::MAX),
                first(g(adj))
                    .and_then(|v| v.as_i64())
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(0),
            ),
            rare: rare_col.map_or(0, |i| u32_of(g(i))),
            hp_recovery: restores(flyff_common::defs::attribute::DST_HP),
            mp_recovery: restores(flyff_common::defs::attribute::DST_MP),
            fp_recovery: restores(flyff_common::defs::attribute::DST_FP),
            flight_speed: f32_of(g(fspeed)),
            flight_lr_angle: f32_of(g(flr)),
            flight_tb_angle: f32_of(g(ftb)),
            use_motion: u32_of(g(umotion)),
            f_fuel_re_max: g(fuel_max)
                .as_i64()
                .and_then(|v| i32::try_from(v).ok())
                .unwrap_or(0),
            skill_ready: ready_col
                .map(|i| u32_of(g(i)))
                .filter(|v| *v != u32::MAX)
                .unwrap_or(0),
        };
        out.insert(row.id, row);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn madrigal() -> WorldInfo {
        WorldInfo {
            id: 1,
            folder: "wdmadrigal".into(),
            mpu: 4,
            lands: (30, 30),
            fly: true,
            housing: false,
        }
    }

    #[test]
    fn the_window_is_three_by_three_with_four_meters_per_unit_and_clipped_at_the_border() {
        let w = madrigal();
        assert_eq!(w.land_edge(), 512.0);
        assert_eq!(w.window_radius(), 1);
        assert_eq!(w.land_of(6971.984, 3336.884), (13, 6));
        let win = w.window(6971.984, 3336.884);
        assert_eq!(win.len(), 9);
        assert!(win.contains(&(12, 5)) && win.contains(&(14, 7)));
        // the corner of the world: four lands
        assert_eq!(w.window(10.0, 10.0).len(), 4);
        assert_eq!(w.window(-10.0, 10.0).len(), 2);
    }

    #[test]
    fn mpu_one_has_a_wider_window() {
        let w = WorldInfo {
            mpu: 1,
            ..madrigal()
        };
        assert_eq!(w.window_radius(), 4);
    }

    #[test]
    fn tables_parse_and_columns_resolve() {
        let v: Value = serde_json::json!({"columns": ["a", "b"], "rows": [[1, "x"], [2, "y"]]});
        let t = Table::parse(&v).unwrap();
        assert_eq!(t.col("b").unwrap(), 1);
        assert!(t.col("c").is_err());
        assert_eq!(t.rows().len(), 2);
    }
}
