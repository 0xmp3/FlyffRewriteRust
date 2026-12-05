//! The world core (read side): opens the data of a profile the way the server does (the original `Resource`, the
//! profile's `overrides/` and the editor layer), and answers questions about a world: what is at a point, what is
//! in a box, where a ray hits, and a top-down map PNG.
//!
//! Everything comes from our own crates: `flyff-data` (worlds, regions, respawns, continents, names),
//! `flyff-formats` (`.lnd` object tables, `.dyo`), `flyff-assets` (the collision build the server uses) and
//! `flyff-sim` (the collision queries of the client sim). The read side writes nothing but the map PNGs; the
//! edit operations ([`edit`]) write only through the editor layer.

pub mod batch;
pub mod clear;
pub mod ctrl;
pub mod edit;
pub mod new_world;
pub mod place;
pub mod query;
pub mod render;
pub mod settings;
pub mod spawn;
pub mod surface;
pub mod terrain;

use crate::layer::{DEFAULT_LAYER, EditorLayer};
use anyhow::{Context, Result, anyhow, bail};
use flyff_common::defs::define::{OT_CTRL, OT_ITEM, OT_MOVER, OT_OBJ, OT_SFX};
use flyff_data::{DataOptions, GameData};
use flyff_formats::dyo::DyoFile;
use flyff_formats::lnd::{LandOptions, LayerMode};
use flyff_formats::objects::{ObjRecord, Placement};
use flyff_sim::CollisionWorld;
use flyff_sim::collision::chunk::Obb;
use flyff_vfs::{Vfs, VfsConfig};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Where the data of a profile lives.
#[derive(Clone, Debug)]
pub struct ProfilePaths {
    /// `v6` or `v15`.
    pub name: String,
    /// The original `Resource` folder (read only).
    pub resource: PathBuf,
    /// The profile's override folder (`.dev-v6/overrides`, `.dev/overrides`); may be missing.
    pub overrides: Option<PathBuf>,
    /// The editor layer (`<home>/editor/main`, [`EditorLayer`]); its `data/` is read above `overrides/`, as the
    /// server does (`paths.editor_dir`). `None`: no layer.
    pub layer: Option<EditorLayer>,
}

/// The default profiles: the paths of the launchers and the test rig. `FLYFF_V6_RESOURCE`,
/// `FLYFF_V15_RESOURCE`, `FLYFF_V6_HOME` and `FLYFF_V15_HOME` replace them.
pub fn default_profiles(repo: &Path) -> Vec<ProfilePaths> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let v6_home = env("FLYFF_V6_HOME").unwrap_or_else(|| repo.join(".dev-v6"));
    let v15_home = env("FLYFF_V15_HOME").unwrap_or_else(|| repo.join(".dev"));
    vec![
        ProfilePaths {
            name: "v6".into(),
            resource: env("FLYFF_V6_RESOURCE")
                .unwrap_or_else(|| PathBuf::from(r"E:\Flyff\_extracted\v6-client-060119\Resource")),
            overrides: Some(v6_home.join("overrides")),
            layer: EditorLayer::new(&v6_home, DEFAULT_LAYER).ok(),
        },
        ProfilePaths {
            name: "v15".into(),
            resource: env("FLYFF_V15_RESOURCE").unwrap_or_else(|| {
                PathBuf::from(r"E:\Flyff\_extracted\VS22-Stable-Base\V15 - Stable Base\Resource")
            }),
            overrides: Some(v15_home.join("overrides")),
            layer: EditorLayer::new(&v15_home, DEFAULT_LAYER).ok(),
        },
    ]
}

/// One `.lnd` static object (`OT_OBJ` and the rest of the land's object table), with its world position.
#[derive(Clone, Debug)]
pub struct LandObject {
    /// Land column and row (from the file name).
    pub land: (u16, u16),
    /// Index in the land's object table (the collision build's `src_ordinal`).
    pub ordinal: u32,
    /// The record.
    pub rec: ObjRecord,
    /// World position.
    pub pos: [f32; 3],
    /// `true` for a record of the land's sfx table (`OT_SFX`, `ordinal` counts in that table).
    pub sfx: bool,
}

/// A world folder, loaded on first use.
pub struct FolderView {
    /// Lower-case folder key (`wdmadrigal`).
    pub key: String,
    /// The folder name as written in `World.inc`.
    pub name: String,
    /// Heights, attributes, water and static collision (built like the server builds it).
    pub collision: CollisionWorld,
    /// Every `.lnd` object of the folder.
    pub objects: Vec<LandObject>,
    /// `(land_x, land_z, ordinal)` of the objects that have a collision instance, to its oriented box.
    pub colliding: BTreeMap<(u16, u16, u32), Obb>,
    /// The `.dyo`: NPCs and ctrls.
    pub dyo: DyoFile,
    /// Load notes (missing files, rejected chunks).
    pub notes: Vec<String>,
}

impl FolderView {
    /// The collision box of a land object (`None` for one without a body, and for every sfx).
    pub fn collider(&self, o: &LandObject) -> Option<&Obb> {
        if o.sfx {
            return None;
        }
        self.colliding.get(&(o.land.0, o.land.1, o.ordinal))
    }
}

/// The loaded data of one profile.
pub struct ProfileData {
    /// The paths.
    pub paths: ProfilePaths,
    /// The layered file system.
    pub vfs: Vfs,
    /// The game data (worlds, regions, respawns, continents, names, models).
    pub game: GameData,
    /// The loader's warnings and errors of this load (`Severity::Warning` and above, as displayed): a data
    /// edit's check compares its own load against these to name only what the edit added.
    pub load_issues: Vec<String>,
    folders: Mutex<BTreeMap<String, Arc<FolderView>>>,
}

/// The whole viewer: profiles load on first use.
pub struct WorldTools {
    profiles: Vec<ProfilePaths>,
    loaded: Mutex<BTreeMap<String, Arc<ProfileData>>>,
    /// Where map PNGs are written.
    pub out_dir: PathBuf,
}

impl WorldTools {
    /// A viewer over `profiles`; map PNGs go to `out_dir`.
    pub fn new(profiles: Vec<ProfilePaths>, out_dir: PathBuf) -> WorldTools {
        WorldTools {
            profiles,
            loaded: Mutex::new(BTreeMap::new()),
            out_dir,
        }
    }

    /// The profile names.
    pub fn profile_names(&self) -> Vec<String> {
        self.profiles.iter().map(|p| p.name.clone()).collect()
    }

    /// The data of profile `name`, loading it on first use (a few seconds).
    pub fn profile(&self, name: &str) -> Result<Arc<ProfileData>> {
        let name = name.to_ascii_lowercase();
        if let Some(p) = self.loaded.lock().map_err(|_| anyhow!("lock"))?.get(&name) {
            return Ok(Arc::clone(p));
        }
        let paths = self
            .profiles
            .iter()
            .find(|p| p.name == name)
            .cloned()
            .ok_or_else(|| {
                anyhow!(
                    "unknown profile {name:?} (known: {:?})",
                    self.profile_names()
                )
            })?;
        let t = Instant::now();
        let mut cfg = VfsConfig::new(&paths.resource);
        if let Some(o) = &paths.overrides
            && o.is_dir()
        {
            cfg = cfg.with_overrides(o);
        }
        if let Some(l) = &paths.layer {
            cfg = cfg.with_editor(l.data_dir());
        }
        let vfs = Vfs::open_lenient(&cfg)
            .with_context(|| format!("open {}", paths.resource.display()))?;
        let opts = DataOptions {
            load_client_data: false,
            ..DataOptions::default()
        };
        let out = flyff_data::load_all(&vfs, &opts).map_err(|e| anyhow!("{e}"))?;
        eprintln!(
            "flyff-editor: profile {name} loaded in {} ms",
            t.elapsed().as_millis()
        );
        let load_issues = crate::data::issues(&out.diags);
        let pd = Arc::new(ProfileData {
            paths,
            vfs,
            game: out.game,
            load_issues,
            folders: Mutex::new(BTreeMap::new()),
        });
        self.loaded
            .lock()
            .map_err(|_| anyhow!("lock"))?
            .insert(name, Arc::clone(&pd));
        Ok(pd)
    }

    /// Drops the loaded data of profile `name`, so the next call reads the files again (after a save into the
    /// editor layer: the VFS index and the game data were built before it).
    pub fn forget(&self, name: &str) {
        if let Ok(mut l) = self.loaded.lock() {
            l.remove(&name.to_ascii_lowercase());
        }
    }
}

impl ProfileData {
    /// The folder key of world `id_or_name` (a world id such as `1`, a define such as `WI_WORLD_MADRIGAL`, or a
    /// folder name such as `WdMadrigal`).
    pub fn folder_key(&self, world: &str) -> Result<(String, Option<u32>)> {
        let w = world.trim();
        let reg = &self.game.worlds;
        if let Ok(id) = w.parse::<u32>() {
            let def = reg
                .worlds
                .get(&id)
                .ok_or_else(|| anyhow!("no world id {id}"))?;
            return Ok((def.folder.to_ascii_lowercase(), Some(id)));
        }
        for def in reg.worlds.values() {
            if def.define_name.eq_ignore_ascii_case(w) || def.folder.eq_ignore_ascii_case(w) {
                return Ok((def.folder.to_ascii_lowercase(), Some(def.id)));
            }
        }
        if reg.folders.contains_key(&w.to_ascii_lowercase()) {
            return Ok((w.to_ascii_lowercase(), None));
        }
        bail!("unknown world {w:?}: give an id (1 = Madrigal), a WI_ define or a folder name")
    }

    /// The loaded folder of `world`, building its collision on first use (Madrigal: some seconds).
    pub fn folder(&self, world: &str) -> Result<Arc<FolderView>> {
        let (key, _) = self.folder_key(world)?;
        if let Some(f) = self.folders.lock().map_err(|_| anyhow!("lock"))?.get(&key) {
            return Ok(Arc::clone(f));
        }
        let t = Instant::now();
        let fv = Arc::new(self.build_folder(&key)?);
        eprintln!(
            "flyff-editor: {}/{key} built in {} ms",
            self.paths.name,
            t.elapsed().as_millis()
        );
        self.folders
            .lock()
            .map_err(|_| anyhow!("lock"))?
            .insert(key, Arc::clone(&fv));
        Ok(fv)
    }

    fn build_folder(&self, key: &str) -> Result<FolderView> {
        use flyff_assets::build::collision as coll;
        let folder = self
            .game
            .worlds
            .folders
            .get(key)
            .ok_or_else(|| anyhow!("{key} is not a loadable world folder"))?;
        let dims = coll::world_dims(&self.game, key).map_err(|e| anyhow!("{e}"))?;
        let (chunks, _report) = coll::build_world_chunks(&self.vfs, &self.game, key, None)
            .map_err(|e| anyhow!("{e}"))?;
        let mut notes = Vec::new();
        let mut decoded = Vec::new();
        for ((x, z), bytes) in chunks {
            match flyff_sim::decode_chunk(&bytes) {
                Ok(c) => decoded.push(c),
                Err(e) => notes.push(format!("land {x}-{z}: {e}")),
            }
        }
        let housing = dims.world_ids.iter().any(|id| coll::is_housing_world(*id));
        let (collision, rejected) =
            coll::world_from_chunks(&dims, housing, decoded).map_err(|e| anyhow!("{e}"))?;
        notes.extend(rejected);
        let mut colliding = BTreeMap::new();
        for lz in 0..collision.lands_h {
            for lx in 0..collision.lands_w {
                if let Some(c) = collision.chunk(lx, lz) {
                    for i in &c.instances {
                        colliding.insert((i.src_land_x, i.src_land_z, i.src_ordinal), i.obb);
                    }
                }
            }
        }
        // The land object tables (the collision chunks keep only the objects with a collision body).
        let mut objects = Vec::new();
        let opts = LandOptions {
            layers: LayerMode::Skip,
        };
        for z in 0..dims.lands_h {
            for x in 0..dims.lands_w {
                let path = coll::lnd_path(key, x, z);
                if !self.vfs.exists(&path) {
                    continue;
                }
                let Ok(bytes) = self.vfs.read(&path) else {
                    notes.push(format!("{path}: unreadable"));
                    continue;
                };
                let land = match flyff_formats::lnd::parse(&bytes, &opts) {
                    Ok(p) => p.value,
                    Err(e) => {
                        notes.push(format!("{path}: {e}"));
                        continue;
                    }
                };
                let pl = Placement {
                    land_x: i32::from(x),
                    land_z: i32::from(z),
                    mpu: u32::from(dims.mpu),
                };
                let tables = [(land.objects, false), (land.sfx.unwrap_or_default(), true)];
                for (records, sfx) in tables {
                    for (i, rec) in records.into_iter().enumerate() {
                        let pos = rec.base.absolute_position(Some(&pl));
                        objects.push(LandObject {
                            land: (x, z),
                            ordinal: i as u32,
                            rec,
                            pos,
                            sfx,
                        });
                    }
                }
            }
        }
        let dyo_path = format!("World/{0}/{0}.dyo", folder.name);
        let dyo = match self.vfs.read(&dyo_path) {
            Ok(b) => match flyff_formats::dyo::parse(&b) {
                Ok(p) => p.value,
                Err(e) => {
                    notes.push(format!("{dyo_path}: {e}"));
                    empty_dyo()
                }
            },
            Err(_) => {
                notes.push(format!("{dyo_path}: missing"));
                empty_dyo()
            }
        };
        Ok(FolderView {
            key: key.to_owned(),
            name: folder.name.clone(),
            collision,
            objects,
            colliding,
            dyo,
            notes,
        })
    }

    /// The model name of an object of type `obj_type` with model index `index` (`mdlObj` / `mdlDyna`).
    pub fn model_name(&self, obj_type: u32, index: u32) -> Option<String> {
        self.game
            .models
            .get(obj_type, index)
            .map(|e| e.name.clone())
    }

    /// A short name of a `.dyo` or respawn object: mover display name, ctrl name, model name.
    pub fn object_name(&self, obj_type: u32, index: u32) -> String {
        match obj_type {
            OT_MOVER => self
                .game
                .movers
                .get(index)
                .map(|m| m.name.clone())
                .unwrap_or_else(|| format!("mover {index}")),
            OT_CTRL => self
                .game
                .ctrls
                .get(index)
                .map(|c| c.name.clone())
                .unwrap_or_else(|| format!("ctrl {index}")),
            OT_ITEM => self
                .game
                .items
                .get(index)
                .map(|i| i.name.clone())
                .unwrap_or_else(|| format!("item {index}")),
            OT_OBJ => self
                .model_name(OT_OBJ, index)
                .unwrap_or_else(|| format!("obj {index}")),
            OT_SFX => self
                .model_name(OT_SFX, index)
                .unwrap_or_else(|| format!("sfx {index}")),
            t => format!("type {t} index {index}"),
        }
    }
}

/// The world AABB `(min, max)` of an oriented box.
pub fn obb_aabb(o: &Obb) -> ([f32; 3], [f32; 3]) {
    let c = [o.center.x, o.center.y, o.center.z];
    let mut lo = c;
    let mut hi = c;
    for k in 0..3 {
        let mut half = 0.0f32;
        for i in 0..3 {
            let a = [o.axis[i].x, o.axis[i].y, o.axis[i].z];
            half += (o.extent[i] * a[k]).abs();
        }
        lo[k] -= half;
        hi[k] += half;
    }
    (lo, hi)
}

/// Whether `p` lies inside an oriented box.
pub fn obb_contains(o: &Obb, p: flyff_common::math::Vec3) -> bool {
    let d = p - o.center;
    (0..3).all(|i| d.dot(o.axis[i]).abs() <= o.extent[i].abs())
}

/// The four xz corners of an oriented box's footprint (the two axes that lie flattest).
pub fn obb_footprint(o: &Obb) -> [[f32; 2]; 4] {
    let mut idx = [0usize, 1, 2];
    idx.sort_by(|&a, &b| {
        o.axis[a]
            .y
            .abs()
            .partial_cmp(&o.axis[b].y.abs())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let (a, b) = (idx[0], idx[1]);
    let ea = o.axis[a] * o.extent[a];
    let eb = o.axis[b] * o.extent[b];
    let c = o.center;
    let p = |sa: f32, sb: f32| {
        let v = c + ea * sa + eb * sb;
        [v.x, v.z]
    };
    [p(1.0, 1.0), p(1.0, -1.0), p(-1.0, -1.0), p(-1.0, 1.0)]
}

fn empty_dyo() -> DyoFile {
    DyoFile {
        records: Vec::new(),
        terminator: flyff_formats::objects::END_OF_LIST,
    }
}

/// The repository root: `--repo`, `FLYFF_REPO`, or the folder above `tools/editor` at build time.
pub fn repo_root(arg: Option<PathBuf>) -> PathBuf {
    arg.or_else(|| std::env::var_os("FLYFF_REPO").map(PathBuf::from))
        .unwrap_or_else(|| {
            let here = Path::new(env!("CARGO_MANIFEST_DIR"));
            here.parent()
                .and_then(Path::parent)
                .map_or_else(|| here.to_path_buf(), Path::to_path_buf)
        })
}
