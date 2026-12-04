//! The editor layer on a small fake data tree: copy on first edit, snapshots, the base warning, revert, and the
//! VFS reading the layer above `overrides/`. No game data needed.
//! `cargo test --profile fasttest -p flyff-editor --test layer`

#![allow(clippy::unwrap_used)]

use flyff_editor::layer::EditorLayer;
use flyff_vfs::{Layer, Vfs, VfsConfig};
use std::path::{Path, PathBuf};

fn put(root: &Path, rel: &str, body: &[u8]) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

struct Tree {
    _t: tempfile::TempDir,
    home: PathBuf,
    res: PathBuf,
    ovr: PathBuf,
}

fn tree() -> Tree {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let res = t.path().join("Resource");
    let ovr = home.join("overrides");
    put(&res, "Masquerade.prj", b"");
    put(
        &res,
        "World/WdMadrigal/WdMadrigal.rgn",
        b"respawn 1\r\nrespawn 2\r\n",
    );
    put(&res, "propItem.txt", b"resource item");
    put(&ovr, "propItem.txt", b"override item");
    Tree {
        _t: t,
        home,
        res,
        ovr,
    }
}

/// The VFS the game would open: Resource, overrides, the layer.
fn vfs(t: &Tree, l: &EditorLayer) -> Vfs {
    Vfs::open(
        &VfsConfig::new(&t.res)
            .with_overrides(&t.ovr)
            .with_editor(l.data_dir()),
    )
    .unwrap()
}

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files_under(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn copy_on_first_edit_then_snapshots() {
    let t = tree();
    let l = EditorLayer::new(&t.home, "main").unwrap();
    let rgn = r"world\wdmadrigal\WDMADRIGAL.RGN";

    // Nothing exists until a save; the read falls through to the base.
    let v = vfs(&t, &l);
    assert!(!l.root().exists());
    assert_eq!(
        l.read(&v, rgn).unwrap().unwrap(),
        b"respawn 1\r\nrespawn 2\r\n"
    );

    // First edit: the file is copied in at the base's spelling, the base goes to the history.
    let r1 = l.save(&v, rgn, b"respawn 1\r\nrespawn 9\r\n").unwrap();
    assert!(r1.first_edit && !r1.unchanged);
    assert_eq!(r1.key, "world/wdmadrigal/wdmadrigal.rgn");
    assert_eq!(
        r1.file,
        l.data_dir().join("World/WdMadrigal/WdMadrigal.rgn")
    );
    assert_eq!(
        std::fs::read(r1.snapshot.as_ref().unwrap()).unwrap(),
        b"respawn 1\r\nrespawn 2\r\n"
    );
    let rec = l
        .record("world/wdmadrigal/wdmadrigal.rgn")
        .unwrap()
        .unwrap();
    assert_eq!(
        (rec.from.as_str(), rec.rel.as_str(), rec.size),
        ("resource", "World/WdMadrigal/WdMadrigal.rgn", 22)
    );
    // The original is untouched.
    assert_eq!(
        std::fs::read(t.res.join("World/WdMadrigal/WdMadrigal.rgn")).unwrap(),
        b"respawn 1\r\nrespawn 2\r\n"
    );

    // The game's VFS now reads the layer.
    let v = vfs(&t, &l);
    let e = v.resolve(rgn).unwrap();
    assert_eq!(e.layer, Layer::Editor);
    assert_eq!(v.read(rgn).unwrap(), b"respawn 1\r\nrespawn 9\r\n");

    // Second edit: the previous layer version is snapshotted; an equal save writes nothing.
    let r2 = l.save(&v, rgn, b"respawn 1\r\nrespawn 7\r\n").unwrap();
    assert!(!r2.first_edit && !r2.unchanged);
    assert_eq!(
        std::fs::read(r2.snapshot.as_ref().unwrap()).unwrap(),
        b"respawn 1\r\nrespawn 9\r\n"
    );
    let r3 = l.save(&v, rgn, b"respawn 1\r\nrespawn 7\r\n").unwrap();
    assert!(r3.unchanged && r3.snapshot.is_none());
    assert_eq!(files_under(&l.history_dir()).len(), 2);
    assert!(
        files_under(&l.data_dir())
            .iter()
            .all(|p| !p.to_string_lossy().ends_with(".editor-tmp"))
    );
    assert!(r2.base_warning.is_none());
}

#[test]
fn override_base_and_the_changed_underneath_warning() {
    let t = tree();
    let l = EditorLayer::new(&t.home, "main").unwrap();
    let v = vfs(&t, &l);
    let r = l.save(&v, "propitem.txt", b"edited item").unwrap();
    // The base is the override, not the Resource file.
    assert_eq!(l.record("propitem.txt").unwrap().unwrap().from, "override");
    assert_eq!(
        std::fs::read(r.snapshot.unwrap()).unwrap(),
        b"override item"
    );
    assert!(l.base_status(&v, "propItem.txt").unwrap().is_none());

    // The converter rewrites the override: the layer warns instead of silently winning.
    put(&t.ovr, "propItem.txt", b"converter output v2");
    let w = l.base_status(&v, "propItem.txt").unwrap().unwrap();
    assert!(w.contains("base changed"), "{w}");
    let r = l.save(&v, "propItem.txt", b"edited again").unwrap();
    assert!(r.base_warning.is_some());

    // A file the editor adds has no base.
    let r = l.save(&v, "Editor/new.txt", b"new").unwrap();
    assert!(r.first_edit && r.snapshot.is_none());
    assert_eq!(l.record("editor/new.txt").unwrap().unwrap().from, "none");
    assert_eq!(l.edited().unwrap().len(), 2);
}

#[test]
fn revert_drops_the_file_and_keeps_its_last_version() {
    let t = tree();
    let l = EditorLayer::new(&t.home, "main").unwrap();
    let v = vfs(&t, &l);
    l.save(&v, "propItem.txt", b"edited item").unwrap();
    let snap = l.revert("PROPITEM.TXT").unwrap().unwrap();
    assert_eq!(std::fs::read(snap).unwrap(), b"edited item");
    assert!(l.record("propitem.txt").unwrap().is_none());
    assert_eq!(vfs(&t, &l).read("propitem.txt").unwrap(), b"override item");
    assert!(l.revert("propitem.txt").unwrap().is_none());
}

#[test]
fn bad_names_and_paths_are_refused() {
    let t = tree();
    assert!(EditorLayer::new(&t.home, "../x").is_err());
    assert!(EditorLayer::new(&t.home, "").is_err());
    let l = EditorLayer::new(&t.home, "main").unwrap();
    let v = vfs(&t, &l);
    assert!(l.save(&v, "../escape.txt", b"x").is_err());
    assert!(l.save(&v, "", b"x").is_err());
}
