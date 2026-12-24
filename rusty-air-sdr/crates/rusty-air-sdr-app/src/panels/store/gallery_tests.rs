// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! Tests of the Images window.

use super::gallery::GalleryPanel;
use super::gallery_io::Done;
use super::*;
use rusty_air_sdr_core::ImageOut;
use rusty_air_sdr_store::gallery::Keep;

fn panel(tag: &str) -> (GalleryPanel, PathBuf) {
    let dir = std::env::temp_dir().join(format!("rustyairsdr-gallery-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let sh: Sh = Rc::default();
    sh.borrow_mut().root = Some(dir.clone());
    (GalleryPanel::new(sh), dir)
}

fn picture(key: &str, w: u32, h: u32, v: u8) -> Arc<ImageOut> {
    Arc::new(ImageOut { key: key.into(), title: format!("Picture {key}"), width: w, height: h, rgba: vec![v; (w * h * 4) as usize], partial: false })
}

/// Wait for the thread to finish one job that has an answer.
fn settle(p: &mut GalleryPanel) {
    let d = p.worker.wait().expect("the gallery thread answers");
    p.take(d);
}

#[test]
fn a_finished_picture_goes_to_the_folder() {
    let (mut p, dir) = panel("keep");
    let img = picture("sstv-1", 320, 256, 90);
    p.keep(&img, Keep::New, "sstv", 1_796_860_800_000);
    settle(&mut p);
    let it = p.index().items[0].clone();
    assert!(it.bytes > 0 && it.id.ends_with("-sstv"), "{it:?}");
    assert_eq!((it.width, it.height, it.title.as_str()), (320, 256, "Picture sstv-1"));
    let images = dir.join("images");
    assert!(images.join(it.file()).is_file() && images.join(it.thumb_file()).is_file());

    // the same picture again keeps its id; another picture gets a new one
    p.keep(&picture("sstv-1", 320, 300, 91), Keep::Replace(it.id.clone()), "sstv", 1_796_860_900_000);
    settle(&mut p);
    assert_eq!((p.index().items.len(), p.index().items[0].height), (1, 300));
    p.keep(&picture("sstv-2", 64, 64, 5), Keep::New, "sstv", 1_796_860_800_000);
    settle(&mut p);
    assert_eq!(p.index().items.len(), 2);
    assert_ne!(p.index().items[0].id, it.id);

    // the thumbnail and the picture come back from the files
    let item = p.index().items[1].clone();
    p.worker.send(gallery_io::Job::Thumb { dir: p.dir(), item: item.clone() });
    assert!(matches!(p.worker.wait(), Some(Done::Thumb(id, px)) if id == item.id && px.w == 160));
    p.worker.send(gallery_io::Job::View { dir: p.dir(), item: item.clone(), max_side: 100 });
    assert!(matches!(p.worker.wait(), Some(Done::View(_, px)) if px.w == 80 && px.h == 75));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn delete_waits_for_undo() {
    let (mut p, dir) = panel("undo");
    for (n, key) in ["a", "b"].iter().enumerate() {
        p.keep(&picture(key, 40, 40, 1), Keep::New, "fax", 1_796_860_800_000 + n as i64 * 1000);
        settle(&mut p);
    }
    let (newest, oldest) = (p.index().items[0].clone(), p.index().items[1].clone());
    let images = dir.join("images");
    p.delete(&newest.id);
    assert_eq!(p.index().items.len(), 1);
    assert!(images.join(newest.file()).is_file(), "the file stays while Undo is possible");
    p.undo_delete();
    assert_eq!(p.index().items[0].id, newest.id);
    assert_eq!(p.selected.as_deref(), Some(newest.id.as_str()));

    p.delete(&oldest.id);
    p.finish_undo();
    // the delete has no answer; the next job with an answer comes after it
    p.keep(&picture("c", 40, 40, 2), Keep::New, "fax", 1_796_860_900_000);
    settle(&mut p);
    assert!(!images.join(oldest.file()).exists() && !images.join(oldest.thumb_file()).exists());
    assert_eq!(p.index().items.len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn small_and_live_pictures_are_not_kept() {
    let (mut p, dir) = panel("skip");
    p.saved.collect = true;
    let small = picture("sstv-9", 8, 8, 1);
    let live = picture("constellation", 200, 200, 1);
    // seen two times, far enough apart for a stable picture
    for now in [0, 60_000] {
        p.check(&[small.clone(), live.clone()], "sstv", now);
    }
    assert!(p.index().items.is_empty());
    let good = picture("sstv-3", 200, 200, 1);
    for now in [0, 60_000] {
        p.check(std::slice::from_ref(&good), "sstv", now);
    }
    assert_eq!(p.index().items.len(), 1);
    settle(&mut p);
    let saved = p.save().unwrap();
    p.load("garbage");
    p.load(&saved);
    assert!(p.saved.collect);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn on_a_phone_the_pictures_go_to_the_shared_folder() {
    let (mut p, dir) = panel("shared");
    // a picture of an older version
    p.keep(&picture("a", 40, 40, 1), Keep::New, "fax", 1_796_860_800_000);
    settle(&mut p);
    let old = p.index().items[0].clone();
    p.keep(&picture("b", 40, 40, 1), Keep::New, "fax", 1_796_860_810_000);
    settle(&mut p);
    let gone = p.index().items[0].clone();

    // the update: a shared folder
    let (own, shared) = (dir.join("images"), dir.join("shared/Images"));
    p.shared = Some(dir.join("shared"));
    p.keep(&picture("c", 40, 40, 2), Keep::New, "fax", 1_796_860_900_000);
    settle(&mut p);
    let new = p.index().items[0].clone();
    for it in [&old, &gone, &new] {
        assert!(shared.join(it.file()).is_file() && !own.join(it.file()).exists());
        assert!(own.join(it.thumb_file()).is_file() && !shared.join(it.thumb_file()).exists(), "thumbnails stay in the app");
    }
    p.worker.send(gallery_io::Job::View { dir: p.dir(), item: old.clone(), max_side: 100 });
    assert!(matches!(p.worker.wait(), Some(Done::View(id, _)) if id == old.id));
    p.delete(&gone.id);
    p.finish_undo();
    p.worker.send(gallery_io::Job::Thumb { dir: p.dir(), item: new });
    assert!(matches!(p.worker.wait(), Some(Done::Thumb(..))));
    assert!(!shared.join(gone.file()).exists() && shared.join(old.file()).exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_picture_is_kept_in_the_app_when_the_shared_folder_takes_none() {
    let (mut p, dir) = panel("fallback");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shared"), b"a file").unwrap();
    p.shared = Some(dir.join("shared"));
    p.keep(&picture("a", 40, 40, 1), Keep::New, "fax", 1_796_860_800_000);
    settle(&mut p);
    let it = p.index().items[0].clone();
    assert!(dir.join("images").join(it.file()).is_file() && p.dir().picture(&it).is_file());

    // a file that is gone is said, not read for ever
    std::fs::remove_file(p.dir().picture(&it)).unwrap();
    p.worker.send(gallery_io::Job::View { dir: p.dir(), item: it.clone(), max_side: 100 });
    settle(&mut p);
    assert_eq!(p.unreadable, Some(it.id));
    let _ = std::fs::remove_dir_all(dir);
}
