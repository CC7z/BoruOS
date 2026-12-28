//! User media indexed by the containing directory. Never follow links outside a library.
use crate::formats::{discover_media, is_supported_media, MediaItem};
use gtk4::{gio, prelude::*};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub type Albums = BTreeMap<PathBuf, Vec<MediaItem>>;

pub fn scan(root: &Path) -> Albums {
    scan_excluding(root, &crate::formats::cache_root_dir())
}

fn scan_excluding(root: &Path, cache: &Path) -> Albums {
    let mut albums = Albums::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        if dir == cache {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut media = false;
        for e in entries.flatten() {
            if e.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                pending.push(e.path())
            } else if kind.is_file() && is_supported_media(&e.path()) {
                media = true;
            }
        }
        if media {
            let (_, mut items, _) = discover_media(&dir);
            items.retain(|i| !i.name.starts_with('.') && !i.path.is_symlink());
            if !items.is_empty() {
                albums.insert(dir, items);
            }
        }
    }
    albums
}

// GIO supports moves across mounts. Never replace an existing photo.
pub fn transfer(item: &MediaItem, dir: &Path, moving: bool) -> Result<(), String> {
    let mut paths = Vec::new();
    for from in std::iter::once(&item.path).chain(item.live_video.iter()) {
        let to = dir.join(from.file_name().ok_or("Dosya adı eksik")?);
        if to.exists() {
            return Err(format!("Aynı adlı dosya var: {}", to.display()));
        }
        paths.push((gio::File::for_path(from), gio::File::for_path(to)));
    }
    for (src, dst) in paths {
        let flags = gio::FileCopyFlags::NONE;
        if moving {
            src.move_(&dst, flags, gio::Cancellable::NONE, None)
        } else {
            src.copy(&dst, flags, gio::Cancellable::NONE, None)
        }
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn thumbnails_do_not_become_albums_in_non_hidden_cache_locations() {
        let root = std::env::temp_dir().join(format!("goru-cache-{}", std::process::id()));
        let cache = root.join("custom-cache/boru-kurtgozu");
        fs::create_dir_all(cache.join("thumbs")).unwrap();
        fs::write(cache.join("thumbs/preview.png"), b"fixture").unwrap();
        fs::write(root.join("original.png"), b"fixture").unwrap();
        let albums = scan_excluding(&root, &cache);
        assert_eq!(albums.len(), 1);
        assert_eq!(albums[&root][0].name, "original.png");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn finds_nested_albums_and_never_overwrites() {
        let root = std::env::temp_dir().join(format!("goru-{}", std::process::id()));
        let dir = root.join("Photos/2026");
        let dest = root.join("Other");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(root.join(".cache")).unwrap();
        fs::create_dir(&dest).unwrap();
        fs::write(dir.join("photo.png"), b"test").unwrap();
        fs::write(root.join(".cache/ignore.jpg"), b"test").unwrap();
        std::os::unix::fs::symlink(&root, dir.join("loop")).unwrap();
        let albums = scan(&root);
        assert_eq!(albums.len(), 1);
        let item = &albums[&dir][0];
        transfer(item, &dest, false).unwrap();
        assert!(transfer(item, &dest, true).is_err());
        assert!(item.path.is_file());
        transfer(item, &root, true).unwrap();
        assert!(!item.path.exists());
        assert_eq!(fs::read(root.join("photo.png")).unwrap(), b"test");
        fs::remove_dir_all(root).unwrap();
    }
}
