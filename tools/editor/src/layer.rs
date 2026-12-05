//! The editor layer (`notes/editor-tools.md`, "The shape"): where every edit goes. Never the original data.
//!
//! ```text
//! <home>/editor/<layer>/
//!     data/                      the edited files, at their Resource spelling; the game's VFS reads this
//!                                folder above overrides/ (server key `paths.editor_dir`, `editor/main/data`)
//!     history/<stamp>/<path>     the previous version of a file, one folder per save (UTC, `2026-12-05_143000.123Z`)
//!     bases.json                 per edited file: which file it was copied from, with size and content hash
//! ```
//!
//! - **Copy on first edit:** a file enters `data/` the first time it is saved; only edited files, never folders.
//! - **History:** each save first copies the version it replaces (the base on the first edit) into
//!   `history/<stamp>/`. Local only; no git (the user, 2026-12-05: world and data files are never uploaded).
//! - **Atomic writes:** a temporary file beside the target, then a rename over it.
//! - **The base can change underneath** (the v6 converter rewrites `overrides/`): `bases.json` keeps the base's
//!   size and `xxh3` content hash from the first edit, and [`EditorLayer::base_status`] says when it moved.
//! - [`EditorLayer::revert`] drops one file from the layer (its last version goes to the history first).
//! - **Undo / redo:** [`EditorLayer::save_group`] saves the files of one edit as one step in `undo/` (the versions
//!   before and after); [`EditorLayer::undo`] and [`EditorLayer::redo`] walk the steps. A revert clears them.
//!
//! The base of a file is looked up in a [`Vfs`] by layer ([`Vfs::resolve_in`]): `overrides/` first, then
//! `Resource/`. The VFS index is built at load, so an override file added since is not seen until a reload.

use anyhow::{Context, Result, anyhow, bail};
use flyff_vfs::{Layer, Vfs, VfsPath};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use xxhash_rust::xxh3::xxh3_64;

/// The default layer's name.
pub const DEFAULT_LAYER: &str = "main";

/// The undo steps kept (ATools keeps 100).
pub const UNDO_LIMIT: usize = 100;

/// Where an edited file came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseRecord {
    /// `"resource"`, `"override"` or `"none"` (a file the editor added).
    pub from: String,
    /// The file's path relative to the layer's `data/` (the base's own spelling).
    pub rel: String,
    /// The base's size at the first edit (0 for `"none"`).
    pub size: u64,
    /// The base's `xxh3_64` at the first edit (0 for `"none"`).
    pub hash: u64,
}

/// What a save did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveReport {
    /// The normalised key (`world/wdmadrigal/wdmadrigal.rgn`).
    pub key: String,
    /// The file written in the layer.
    pub file: PathBuf,
    /// The copy of the replaced version (`None` when nothing changed or the file is new).
    pub snapshot: Option<PathBuf>,
    /// `true` when this save copied the file into the layer.
    pub first_edit: bool,
    /// `true` when the bytes equal the current version: nothing was written.
    pub unchanged: bool,
    /// The warning when the base changed since the first edit.
    pub base_warning: Option<String>,
}

/// One named layer of one profile home.
#[derive(Clone, Debug)]
pub struct EditorLayer {
    root: PathBuf,
}

fn layer_name(l: Layer) -> &'static str {
    match l {
        Layer::Resource => "resource",
        Layer::Override => "override",
        Layer::Editor => "editor",
    }
}

fn io<T>(r: std::io::Result<T>, what: &str, p: &Path) -> Result<T> {
    r.with_context(|| format!("{what} {}", p.display()))
}

/// Writes `bytes` to `path` through a temporary file and a rename.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        io(std::fs::create_dir_all(dir), "create", dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".editor-tmp");
    let tmp = PathBuf::from(tmp);
    io(std::fs::write(&tmp, bytes), "write", &tmp)?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("rename onto {}", path.display()));
    }
    Ok(())
}

fn stamp() -> String {
    let now: chrono::DateTime<chrono::Utc> = std::time::SystemTime::now().into();
    now.format("%Y-%m-%d_%H%M%S%.3fZ").to_string()
}

impl EditorLayer {
    /// The layer `name` of the profile home `home` (`<home>/editor/<name>`). Nothing is created until a save.
    pub fn new(home: &Path, name: &str) -> Result<EditorLayer> {
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            bail!("layer name {name:?}: use letters, digits, '-' and '_'");
        }
        Ok(EditorLayer {
            root: home.join("editor").join(name),
        })
    }

    /// The layer folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The edited files (the VFS root of this layer).
    pub fn data_dir(&self) -> PathBuf {
        self.root.join("data")
    }

    /// The snapshots.
    pub fn history_dir(&self) -> PathBuf {
        self.root.join("history")
    }

    fn bases_path(&self) -> PathBuf {
        self.root.join("bases.json")
    }

    fn load_bases(&self) -> Result<Map<String, Value>> {
        let p = self.bases_path();
        if !p.exists() {
            return Ok(Map::new());
        }
        let text = io(std::fs::read_to_string(&p), "read", &p)?;
        match serde_json::from_str(&text).with_context(|| format!("parse {}", p.display()))? {
            Value::Object(m) => Ok(m),
            _ => bail!("{} is not a JSON object", p.display()),
        }
    }

    fn store_bases(&self, m: &Map<String, Value>) -> Result<()> {
        let text = serde_json::to_string_pretty(&Value::Object(m.clone()))?;
        write_atomic(&self.bases_path(), text.as_bytes())
    }

    /// The edited files, by key.
    pub fn edited(&self) -> Result<Vec<(String, BaseRecord)>> {
        Ok(self
            .load_bases()?
            .into_iter()
            .filter_map(|(k, v)| Some((k, record_of(&v)?)))
            .collect())
    }

    /// The record of `path` (any spelling), when the file is in the layer.
    pub fn record(&self, path: &str) -> Result<Option<BaseRecord>> {
        let key = normalize(path)?;
        Ok(self.load_bases()?.get(key.as_str()).and_then(record_of))
    }

    /// The base of `path` below this layer (`overrides/`, then `Resource/`), with its spelling relative to its root.
    fn base_of(vfs: &Vfs, key: &str) -> Option<(Layer, PathBuf, String)> {
        let cfg = vfs.config();
        for (layer, root) in [
            (Layer::Override, cfg.overrides_dir.as_deref()),
            (Layer::Resource, Some(cfg.resource_dir.as_path())),
        ] {
            let (Some(e), Some(root)) = (vfs.resolve_in(layer, key), root) else {
                continue;
            };
            let rel = e
                .real
                .strip_prefix(root)
                .ok()
                .and_then(Path::to_str)
                .map_or_else(|| key.to_owned(), |s| s.replace('\\', "/"));
            return Some((layer, e.real.clone(), rel));
        }
        None
    }

    /// The current bytes of `path`: the layer's copy, else the base. `None` when neither exists.
    pub fn read(&self, vfs: &Vfs, path: &str) -> Result<Option<Vec<u8>>> {
        let key = normalize(path)?;
        if let Some(rec) = self.record(key.as_str())? {
            let f = self.data_dir().join(&rec.rel);
            if f.exists() {
                return io(std::fs::read(&f), "read", &f).map(Some);
            }
        }
        match Self::base_of(vfs, key.as_str()) {
            Some((_, real, _)) => io(std::fs::read(&real), "read", &real).map(Some),
            None => Ok(None),
        }
    }

    /// The warning when the base of an edited file changed since its first edit (`None`: unchanged, or not edited).
    pub fn base_status(&self, vfs: &Vfs, path: &str) -> Result<Option<String>> {
        let key = normalize(path)?;
        let Some(rec) = self.record(key.as_str())? else {
            return Ok(None);
        };
        Ok(base_warning(vfs, key.as_str(), &rec))
    }

    /// Saves `bytes` as the new version of `path` (copy on first edit, a snapshot of the replaced version, an
    /// atomic write).
    pub fn save(&self, vfs: &Vfs, path: &str, bytes: &[u8]) -> Result<SaveReport> {
        let key = normalize(path)?;
        let mut bases = self.load_bases()?;
        let existing = bases.get(key.as_str()).and_then(record_of);
        let first_edit = existing.is_none();
        let (rec, previous) = match existing {
            Some(rec) => {
                let f = self.data_dir().join(&rec.rel);
                let prev = if f.exists() {
                    Some(io(std::fs::read(&f), "read", &f)?)
                } else {
                    None
                };
                (rec, prev)
            }
            None => match Self::base_of(vfs, key.as_str()) {
                Some((layer, real, rel)) => {
                    let b = io(std::fs::read(&real), "read", &real)?;
                    let rec = BaseRecord {
                        from: layer_name(layer).to_owned(),
                        rel,
                        size: b.len() as u64,
                        hash: xxh3_64(&b),
                    };
                    (rec, Some(b))
                }
                None => (
                    BaseRecord {
                        from: "none".to_owned(),
                        rel: path.replace('\\', "/").trim_start_matches('/').to_owned(),
                        size: 0,
                        hash: 0,
                    },
                    None,
                ),
            },
        };
        let file = self.data_dir().join(&rec.rel);
        let base_warning = base_warning(vfs, key.as_str(), &rec);
        if previous.as_deref() == Some(bytes) {
            return Ok(SaveReport {
                key: key.to_string(),
                file,
                snapshot: None,
                first_edit,
                unchanged: true,
                base_warning,
            });
        }
        let snapshot = match &previous {
            Some(prev) => Some(self.snapshot(&rec.rel, prev)?),
            None => None,
        };
        write_atomic(&file, bytes)?;
        if first_edit {
            bases.insert(key.to_string(), record_json(&rec));
            self.store_bases(&bases)?;
        }
        Ok(SaveReport {
            key: key.to_string(),
            file,
            snapshot,
            first_edit,
            unchanged: false,
            base_warning,
        })
    }

    /// Drops `path` from the layer: its last version goes to the history, then the game reads the base again.
    /// Returns the snapshot, or `None` when the file was not in the layer.
    pub fn revert(&self, path: &str) -> Result<Option<PathBuf>> {
        let key = normalize(path)?;
        let mut bases = self.load_bases()?;
        let Some(rec) = bases.get(key.as_str()).and_then(record_of) else {
            return Ok(None);
        };
        let f = self.data_dir().join(&rec.rel);
        let snap = if f.exists() {
            let b = io(std::fs::read(&f), "read", &f)?;
            let s = self.snapshot(&rec.rel, &b)?;
            io(std::fs::remove_file(&f), "remove", &f)?;
            Some(s)
        } else {
            None
        };
        bases.remove(key.as_str());
        self.store_bases(&bases)?;
        Ok(snap)
    }

    // ---- undo / redo ------------------------------------------------------------------------------------------
    //
    // `undo/journal.json` = `{"next": n, "undo": [id...], "redo": [id...]}`; step `undo/<id>/` holds `step.json`
    // (`{"label", "files": [{"key", "rel", "was_in_layer"}]}`) and the versions `before/<rel>` (when the file was in
    // the layer) and `after/<rel>`. One step per edit, whatever number of files it saved.

    fn undo_dir(&self) -> PathBuf {
        self.root().join("undo")
    }

    fn load_journal(&self) -> Result<Value> {
        let f = self.undo_dir().join("journal.json");
        if !f.exists() {
            return Ok(json!({"next": 1, "undo": [], "redo": []}));
        }
        let t = io(std::fs::read_to_string(&f), "read", &f)?;
        serde_json::from_str(&t).with_context(|| format!("{}", f.display()))
    }

    fn store_journal(&self, j: &Value) -> Result<()> {
        let f = self.undo_dir().join("journal.json");
        write_atomic(&f, serde_json::to_string_pretty(j)?.as_bytes())
    }

    fn drop_steps(&self, ids: &[Value]) {
        for id in ids {
            if let Some(n) = id.as_u64() {
                let _ = std::fs::remove_dir_all(self.undo_dir().join(n.to_string()));
            }
        }
    }

    /// Saves several files as ONE undo step called `label` (an edit that touches four land files is undone at
    /// once). Clears the redo list; keeps the last [`UNDO_LIMIT`] steps.
    pub fn save_group(
        &self,
        vfs: &Vfs,
        label: &str,
        files: &[(String, Vec<u8>)],
    ) -> Result<Vec<SaveReport>> {
        let mut j = self.load_journal()?;
        let id = j["next"].as_u64().unwrap_or(1);
        let dir = self.undo_dir().join(id.to_string());
        let mut entries = Vec::new();
        let mut reports = Vec::new();
        for (path, bytes) in files {
            let key = normalize(path)?;
            let before = self.record(key.as_str())?;
            if let Some(rec) = &before {
                let f = self.data_dir().join(&rec.rel);
                if f.exists() {
                    let b = io(std::fs::read(&f), "read", &f)?;
                    write_atomic(&dir.join("before").join(&rec.rel), &b)?;
                }
            }
            let rep = self.save(vfs, path, bytes)?;
            let rec = self
                .record(key.as_str())?
                .context("the saved file has no record")?;
            write_atomic(&dir.join("after").join(&rec.rel), bytes)?;
            entries.push(json!({"key": key.as_str(), "path": path, "rel": rec.rel, "was_in_layer": before.is_some()}));
            reports.push(rep);
        }
        write_atomic(
            &dir.join("step.json"),
            serde_json::to_string_pretty(&json!({"label": label, "files": entries}))?.as_bytes(),
        )?;
        let redo = j["redo"].as_array().cloned().unwrap_or_default();
        self.drop_steps(&redo);
        let mut undo = j["undo"].as_array().cloned().unwrap_or_default();
        undo.push(json!(id));
        while undo.len() > UNDO_LIMIT {
            let old = undo.remove(0);
            self.drop_steps(&[old]);
        }
        j["undo"] = json!(undo);
        j["redo"] = json!([]);
        j["next"] = json!(id + 1);
        self.store_journal(&j)?;
        Ok(reports)
    }

    /// The labels of the undo and redo lists (last first).
    pub fn steps(&self) -> Result<(Vec<String>, Vec<String>)> {
        let j = self.load_journal()?;
        let labels = |k: &str| -> Vec<String> {
            j[k].as_array()
                .into_iter()
                .flatten()
                .rev()
                .filter_map(|id| id.as_u64())
                .map(|id| {
                    std::fs::read_to_string(self.undo_dir().join(id.to_string()).join("step.json"))
                        .ok()
                        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                        .and_then(|v| v["label"].as_str().map(str::to_owned))
                        .unwrap_or_else(|| format!("step {id}"))
                })
                .collect()
        };
        Ok((labels("undo"), labels("redo")))
    }

    /// Undoes the last step: each of its files goes back to its version before (or leaves the layer when the step
    /// added it). Answers the step's label, `None` when there is nothing to undo.
    pub fn undo(&self, vfs: &Vfs) -> Result<Option<String>> {
        self.step_back_or_forth(vfs, true)
    }

    /// Redoes the last undone step.
    pub fn redo(&self, vfs: &Vfs) -> Result<Option<String>> {
        self.step_back_or_forth(vfs, false)
    }

    fn step_back_or_forth(&self, vfs: &Vfs, back: bool) -> Result<Option<String>> {
        let (from, to) = if back {
            ("undo", "redo")
        } else {
            ("redo", "undo")
        };
        let mut j = self.load_journal()?;
        let mut list = j[from].as_array().cloned().unwrap_or_default();
        let Some(id) = list.pop() else {
            return Ok(None);
        };
        let n = id.as_u64().context("a bad step id")?;
        let dir = self.undo_dir().join(n.to_string());
        let step: Value = serde_json::from_str(&io(
            std::fs::read_to_string(dir.join("step.json")),
            "read",
            &dir.join("step.json"),
        )?)?;
        for f in step["files"].as_array().into_iter().flatten() {
            let (Some(path), Some(rel)) = (f["path"].as_str(), f["rel"].as_str()) else {
                bail!("step {n}: a bad file entry");
            };
            if back {
                if f["was_in_layer"].as_bool() == Some(true) {
                    let b = dir.join("before").join(rel);
                    let bytes = io(std::fs::read(&b), "read", &b)?;
                    self.save(vfs, path, &bytes)?;
                } else {
                    self.revert(path)?;
                }
            } else {
                let a = dir.join("after").join(rel);
                let bytes = io(std::fs::read(&a), "read", &a)?;
                self.save(vfs, path, &bytes)?;
            }
        }
        j[from] = json!(list);
        let mut other = j[to].as_array().cloned().unwrap_or_default();
        other.push(id);
        j[to] = json!(other);
        self.store_journal(&j)?;
        Ok(Some(step["label"].as_str().unwrap_or("").to_owned()))
    }

    /// Forgets every undo and redo step (a whole-file revert makes them meaningless).
    pub fn clear_steps(&self) -> Result<()> {
        let j = self.load_journal()?;
        let mut all = j["undo"].as_array().cloned().unwrap_or_default();
        all.extend(j["redo"].as_array().cloned().unwrap_or_default());
        self.drop_steps(&all);
        let next = j["next"].as_u64().unwrap_or(1);
        self.store_journal(&json!({"next": next, "undo": [], "redo": []}))
    }

    /// Copies `bytes` to `history/<stamp>/<rel>` (a fresh folder name if that file is already there).
    fn snapshot(&self, rel: &str, bytes: &[u8]) -> Result<PathBuf> {
        let base = stamp();
        for n in 1..1000 {
            let dir = if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            let p = self.history_dir().join(dir).join(rel);
            if !p.exists() {
                write_atomic(&p, bytes)?;
                return Ok(p);
            }
        }
        Err(anyhow!("no free snapshot folder for {rel}"))
    }
}

fn normalize(path: &str) -> Result<VfsPath> {
    Vfs::normalize(path).map_err(|e| anyhow!("{e}"))
}

fn record_json(r: &BaseRecord) -> Value {
    json!({
        "from": r.from,
        "rel": r.rel,
        "size": r.size,
        "xxh3": format!("{:016x}", r.hash),
    })
}

fn record_of(v: &Value) -> Option<BaseRecord> {
    Some(BaseRecord {
        from: v.get("from")?.as_str()?.to_owned(),
        rel: v.get("rel")?.as_str()?.to_owned(),
        size: v.get("size")?.as_u64()?,
        hash: u64::from_str_radix(v.get("xxh3")?.as_str()?, 16).ok()?,
    })
}

/// Compares the base below the layer now with the record of the first edit.
fn base_warning(vfs: &Vfs, key: &str, rec: &BaseRecord) -> Option<String> {
    let now = EditorLayer::base_of(vfs, key);
    match (rec.from.as_str(), now) {
        ("none", None) => None,
        ("none", Some((l, _, _))) => Some(format!(
            "{key}: added by the editor, but a {} file exists now below the layer",
            layer_name(l)
        )),
        (_, None) => Some(format!(
            "{key}: the {} file it was copied from is gone",
            rec.from
        )),
        (from, Some((l, real, _))) => {
            let b = std::fs::read(&real).ok()?;
            let same =
                layer_name(l) == from && b.len() as u64 == rec.size && xxh3_64(&b) == rec.hash;
            (!same).then(|| {
                format!(
                    "{key}: the base changed since the first edit (was the {from} file, {} bytes; now the {} file, {} bytes): the layer's copy hides that change",
                    rec.size,
                    layer_name(l),
                    b.len()
                )
            })
        }
    }
}
