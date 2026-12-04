//! The layer order: editor layer over `overrides/` over `Resource/`, and the per-layer lookups.

#![allow(clippy::unwrap_used)]

use flyff_vfs::{Layer, Vfs, VfsConfig};
use std::path::Path;

fn put(root: &Path, rel: &str, body: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

#[test]
fn editor_layer_wins_over_overrides_and_resource() {
    let t = tempfile::tempdir().unwrap();
    let (res, ovr, ed) = (
        t.path().join("Resource"),
        t.path().join("overrides"),
        t.path().join("editor"),
    );
    put(&res, "Masquerade.prj", "");
    put(&res, "World/WdMadrigal/WdMadrigal.rgn", "resource");
    put(&res, "Spec_Item.txt", "resource");
    put(&res, "only-resource.txt", "resource");
    put(&ovr, "world/wdmadrigal/wdmadrigal.rgn", "override");
    put(&ovr, "Spec_Item.txt", "override");
    put(&ed, "WORLD/WdMadrigal/WdMadrigal.rgn", "editor");
    put(&ed, "added-by-editor.txt", "editor");

    let vfs = Vfs::open(&VfsConfig::new(&res).with_overrides(&ovr).with_editor(&ed)).unwrap();
    let read = |p: &str| String::from_utf8(vfs.read(p).unwrap()).unwrap();
    assert_eq!(read(r"World\WdMadrigal\WdMadrigal.rgn"), "editor");
    assert_eq!(read("spec_item.txt"), "override");
    assert_eq!(read("only-resource.txt"), "resource");
    assert_eq!(read("added-by-editor.txt"), "editor");
    assert_eq!(
        vfs.resolve("world/wdmadrigal/wdmadrigal.rgn")
            .unwrap()
            .layer,
        Layer::Editor
    );

    // Each layer stays reachable on its own (the editor finds its base file this way).
    let rgn = "world/wdmadrigal/wdmadrigal.rgn";
    assert_eq!(
        vfs.resolve_in(Layer::Override, rgn).unwrap().layer,
        Layer::Override
    );
    assert_eq!(
        vfs.resolve_in(Layer::Resource, rgn).unwrap().layer,
        Layer::Resource
    );
    assert!(vfs.resolve_in(Layer::Editor, "spec_item.txt").is_none());

    // Iteration and listing see one entry per key, the top layer's.
    assert_eq!(vfs.len(), 5);
    let listed: Vec<_> = vfs
        .list_dir("world/wdmadrigal")
        .iter()
        .map(|e| e.layer)
        .collect();
    assert_eq!(listed, vec![Layer::Editor]);

    // A missing editor directory means no layer.
    let none = Vfs::open(
        &VfsConfig::new(&res)
            .with_overrides(&ovr)
            .with_editor(t.path().join("nope")),
    )
    .unwrap();
    assert_eq!(
        String::from_utf8(none.read(rgn).unwrap()).unwrap(),
        "override"
    );
}
