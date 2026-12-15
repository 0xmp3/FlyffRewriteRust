//! ours: retail V15's theme folders seen flat (B83, the VS19 port).
//!
//! Upstream asks for window art and atlases as flat `theme/<file>`, the layout of the VS22 repack, which copied
//! everything up from `Theme\Default\`. Retail (VS19) keeps them where its client looks: `Theme\Default\`
//! (`DIR_THEME`, `path.h`) and `Theme\<language>\` (`MakePath(dir, lang, file)`, `path.cpp`), and `/res` never
//! serves `theme/default/` (`flyff-assets` `res.rs`). So, in the Resource layer only: every file directly in
//! `theme/english/` and then `theme/default/` also gets the key `theme/<file>`, unless that key exists. A flat
//! file always wins, so VS22 (a flat copy of each of its 637 `Default` files) gets no alias; the language folder
//! wins over `Default`, as the VS19 trial's overrides did.

use crate::index::{Layer, VfsEntry};
use std::collections::BTreeMap;

/// The language folder read before `theme/default/` (the client is English).
const LANGUAGE_DIR: &str = "theme/english/";
/// Retail's `DIR_THEME`.
const DEFAULT_DIR: &str = "theme/default/";

/// Adds the flat `theme/<file>` aliases to the Resource map; returns how many were added.
pub(crate) fn add_flat_aliases(resource: &mut BTreeMap<crate::VfsPath, VfsEntry>) -> usize {
    let mut add: BTreeMap<crate::VfsPath, VfsEntry> = BTreeMap::new();
    for dir in [LANGUAGE_DIR, DEFAULT_DIR] {
        for (key, e) in resource.iter() {
            let Some(name) = key.as_str().strip_prefix(dir) else {
                continue;
            };
            if name.contains('/') || e.layer != Layer::Resource {
                continue;
            }
            let Ok(flat) = crate::path::normalize(&format!("theme/{name}")) else {
                continue;
            };
            if resource.contains_key(flat.as_str()) || add.contains_key(flat.as_str()) {
                continue;
            }
            let mut alias = e.clone();
            alias.path = flat.clone();
            add.insert(flat, alias);
        }
    }
    let n = add.len();
    resource.extend(add);
    n
}

#[cfg(test)]
mod tests {
    use crate::{Vfs, VfsConfig};
    use std::fs;

    #[test]
    fn retail_theme_folders_seen_flat_and_flat_files_win() {
        let root = std::env::temp_dir().join(format!("ours-theme-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let theme = root.join("Theme");
        fs::create_dir_all(theme.join("Default").join("Sub")).unwrap();
        fs::create_dir_all(theme.join("English")).unwrap();
        fs::write(root.join("Masquerade.prj"), b"").unwrap();
        fs::write(theme.join("Default").join("WndTile00.tga"), b"default").unwrap();
        fs::write(theme.join("Default").join("Both.bmp"), b"default").unwrap();
        fs::write(theme.join("English").join("Both.bmp"), b"english").unwrap();
        fs::write(theme.join("Default").join("Flat.inc"), b"default").unwrap();
        fs::write(theme.join("Flat.inc"), b"flat").unwrap();
        fs::write(theme.join("Default").join("Sub").join("Deep.tga"), b"deep").unwrap();

        let vfs = Vfs::open(&VfsConfig::new(&root)).unwrap();
        assert_eq!(vfs.read(r"Theme\WndTile00.tga").unwrap(), b"default");
        assert_eq!(
            vfs.read("theme/both.bmp").unwrap(),
            b"english",
            "language over Default"
        );
        assert_eq!(
            vfs.read("theme/flat.inc").unwrap(),
            b"flat",
            "a flat file wins"
        );
        assert!(
            !vfs.exists("theme/deep.tga"),
            "only files directly in the folder"
        );
        assert!(!vfs.exists("theme/sub/deep.tga"));
        assert_eq!(
            vfs.read(r"Theme\Default\WndTile00.tga").unwrap(),
            b"default"
        );
        let _ = fs::remove_dir_all(&root);
    }
}
