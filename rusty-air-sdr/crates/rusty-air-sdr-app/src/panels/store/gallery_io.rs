// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors

//! The file work of the Images window, on one thread: write a picture and
//! its thumbnail as PNG, read them back, delete files, write the index.
//! The window never waits for the disk.

use egui::ColorImage;
use rusty_air_sdr_core::ImageOut;
use rusty_air_sdr_store::gallery::{self, Index, Item};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

/// A picture in memory: RGBA, row by row.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Pixels {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl Pixels {
    pub fn color_image(&self) -> ColorImage {
        ColorImage::from_rgba_unmultiplied([self.w as usize, self.h as usize], &self.rgba)
    }

    /// The picture made smaller (nearest pixel) so that no side is longer
    /// than `max_side`.
    pub fn shrunk(self, max_side: usize) -> Pixels {
        let (w, h) = (self.w as usize, self.h as usize);
        let step = w.max(h).div_ceil(max_side.max(1)).max(1);
        if step == 1 {
            return self;
        }
        let (ow, oh) = (w.div_ceil(step), h.div_ceil(step));
        let mut rgba = Vec::with_capacity(ow * oh * 4);
        for y in (0..h).step_by(step) {
            for x in (0..w).step_by(step) {
                let i = (y * w + x) * 4;
                rgba.extend_from_slice(&self.rgba[i..i + 4]);
            }
        }
        Pixels { w: ow as u32, h: oh as u32, rgba }
    }
}

pub(super) fn write_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<u64, String> {
    if w == 0 || h == 0 || rgba.len() != w as usize * h as usize * 4 {
        return Err("the picture has no pixels".into());
    }
    let err = |e: &dyn std::fmt::Display| format!("cannot write {}: {e}", path.display());
    let tmp = path.with_extension("png.tmp");
    let write = || {
        let f = std::fs::File::create(&tmp).map_err(|e| err(&e))?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut wr = enc.write_header().map_err(|e| err(&e))?;
        wr.write_image_data(rgba).map_err(|e| err(&e))?;
        wr.finish().map_err(|e| err(&e))?;
        std::fs::rename(&tmp, path).map_err(|e| err(&e))
    };
    if let Err(e) = write() {
        // a part of a file (the disk is full) only takes space
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0))
}

pub(super) fn read_png(path: &Path) -> Result<Pixels, String> {
    let err = |e: &dyn std::fmt::Display| format!("cannot read {}: {e}", path.display());
    let f = std::fs::File::open(path).map_err(|e| err(&e))?;
    let mut dec = png::Decoder::new(std::io::BufReader::new(f));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = dec.read_info().map_err(|e| err(&e))?;
    let size = r.output_buffer_size().ok_or_else(|| err(&"the picture is too large"))?;
    let mut buf = vec![0; size];
    let info = r.next_frame(&mut buf).map_err(|e| err(&e))?;
    buf.truncate(info.buffer_size());
    let n = info.width as usize * info.height as usize;
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Indexed => return Err(err(&"this colour type is not supported")),
    };
    if rgba.len() != n * 4 {
        return Err(err(&"the picture data is short"));
    }
    Ok(Pixels { w: info.width, h: info.height, rgba })
}

/// Where the gallery keeps its files.
#[derive(Clone)]
pub(super) struct Dirs {
    /// The index and the thumbnails, and without `shared` the pictures too.
    pub own: PathBuf,
    /// Android: the folder of the pictures that a file manager can open. The index stays in `own`,
    /// because after a reinstall the app cannot write over its old file here.
    pub shared: Option<PathBuf>,
}

impl Dirs {
    /// The folder for a new picture, and for "Open folder".
    pub fn pictures(&self) -> &Path {
        self.shared.as_deref().unwrap_or(&self.own)
    }

    /// The file of a picture: a picture of an older version is in `own` until it is moved.
    pub fn picture(&self, it: &Item) -> PathBuf {
        let old = self.own.join(it.file());
        if self.shared.is_some() && old.exists() { old } else { self.pictures().join(it.file()) }
    }

    fn thumb(&self, it: &Item) -> PathBuf {
        self.own.join(it.thumb_file())
    }
}

/// Work for the thread.
pub(super) enum Job {
    /// Write the picture and its thumbnail; the answer has the file size.
    Keep { dir: Dirs, item: Item, img: Arc<ImageOut> },
    Thumb { dir: Dirs, item: Item },
    /// Move the picture files of an older version to the shared folder.
    Share { dir: Dirs, items: Vec<Item> },
    /// Read the picture for the viewer, no side longer than `max_side`.
    View { dir: Dirs, item: Item, max_side: usize },
    Delete { dir: Dirs, items: Vec<Item> },
    Index { dir: Dirs, index: Index },
    /// Write a picture of the viewer to a file that the user chose.
    Export { path: PathBuf, px: Pixels },
    Copy { from: PathBuf, to: PathBuf },
}

/// What the thread did.
pub(super) enum Done {
    Kept(Item),
    /// The picture with this id could not be written.
    KeepFailed(String, String),
    Thumb(String, Pixels),
    View(String, Pixels),
    /// The picture with this id could not be read.
    ViewFailed(String, String),
    /// A line for the status text.
    Note(String),
}

fn run(job: Job) -> Option<Done> {
    Some(match job {
        Job::Keep { dir, mut item, img } => {
            if let Err(e) = std::fs::create_dir_all(&dir.own) {
                return Some(Done::KeepFailed(item.id, format!("cannot make {}: {e}", dir.own.display())));
            }
            let _ = std::fs::create_dir_all(dir.pictures());
            let (t, tw, th) = gallery::make_thumb(&img.rgba, img.width, img.height);
            let write = |p: &Path| write_png(p, img.width, img.height, &img.rgba);
            // where the shared folder takes no files, the picture is kept in the app
            let wrote = write(&dir.picture(&item)).or_else(|e| if dir.shared.is_some() { write(&dir.own.join(item.file())) } else { Err(e) }).and_then(|n| Ok(n + write_png(&dir.thumb(&item), tw, th, &t)?));
            match wrote {
                Ok(n) => {
                    item.bytes = n;
                    Done::Kept(item)
                }
                Err(e) => Done::KeepFailed(item.id, e),
            }
        }
        Job::Thumb { dir, item } => match read_png(&dir.thumb(&item)) {
            Ok(px) => Done::Thumb(item.id, px),
            // no thumbnail file (an old or a copied picture): make it from the picture
            Err(_) => match read_png(&dir.picture(&item)) {
                Ok(px) => {
                    let (t, w, h) = gallery::make_thumb(&px.rgba, px.w, px.h);
                    let _ = write_png(&dir.thumb(&item), w, h, &t);
                    Done::Thumb(item.id, Pixels { w, h, rgba: t })
                }
                Err(e) => Done::Note(e),
            },
        },
        Job::View { dir, item, max_side } => match read_png(&dir.picture(&item)) {
            Ok(px) => Done::View(item.id, px.shrunk(max_side)),
            Err(e) => Done::ViewFailed(item.id, e),
        },
        Job::Delete { dir, items } => {
            for it in items {
                let _ = std::fs::remove_file(dir.picture(&it));
                let _ = std::fs::remove_file(dir.thumb(&it));
            }
            return None;
        }
        Job::Share { dir, items } => {
            share(&dir, &items);
            return None;
        }
        Job::Index { dir, index } => match index.save(&dir.own) {
            Ok(()) => return None,
            Err(e) => Done::Note(format!("cannot write the picture index: {e}")),
        },
        Job::Export { path, px } => match crate::filedlg::written(&path, write_png(&path, px.w, px.h, &px.rgba)) {
            Ok(_) => Done::Note(format!("saved {}", path.display())),
            Err(e) => Done::Note(e),
        },
        Job::Copy { from, to } => match crate::filedlg::written(&to, std::fs::copy(&from, &to)) {
            Ok(_) => Done::Note(format!("saved {}", to.display())),
            Err(e) => Done::Note(format!("cannot write {}: {e}", to.display())),
        },
    })
}

/// Moves the pictures of an older version to the shared folder. One that cannot be moved (the storage
/// is full) stays, and the gallery still shows it.
#[cfg(any(target_os = "android", test))]
fn share(dir: &Dirs, items: &[Item]) {
    let Some(shared) = &dir.shared else { return };
    for it in items {
        let old = dir.own.join(it.file());
        if old.exists()
            && let Err(e) = crate::move_files::move_file(&old, &shared.join(it.file()))
        {
            log::warn!("{} was not moved: {e}", old.display());
        }
    }
}

/// The desktop has no shared folder.
#[cfg(not(any(target_os = "android", test)))]
fn share(_: &Dirs, _: &[Item]) {}

/// The thread; it starts with the first job.
#[derive(Default)]
pub(super) struct Worker {
    link: Option<(Sender<Job>, Receiver<Done>)>,
}

impl Worker {
    pub fn send(&mut self, job: Job) {
        let (tx, _) = self.link.get_or_insert_with(|| {
            let (jtx, jrx) = channel::<Job>();
            let (dtx, drx) = channel::<Done>();
            let spawned = std::thread::Builder::new().name("gallery".into()).spawn(move || {
                for job in jrx {
                    if let Some(d) = run(job)
                        && dtx.send(d).is_err()
                    {
                        break;
                    }
                }
            });
            if let Err(e) = spawned {
                log::error!("gallery: cannot start the thread: {e}");
            }
            (jtx, drx)
        });
        let _ = tx.send(job);
    }

    /// The next finished job, if one is ready.
    pub fn poll(&mut self) -> Option<Done> {
        self.link.as_ref()?.1.try_recv().ok()
    }

    /// Wait for the next finished job (tests).
    #[cfg(test)]
    pub fn wait(&mut self) -> Option<Done> {
        self.link.as_ref()?.1.recv_timeout(std::time::Duration::from_secs(20)).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trip_and_shrink() {
        let dir = std::env::temp_dir().join(format!("rustyairsdr-gallery-io-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let px = Pixels { w: 3, h: 2, rgba: (0..24).collect() };
        let p = dir.join("a.png");
        assert!(write_png(&p, 3, 2, &px.rgba).unwrap() > 0);
        assert!(read_png(&p).unwrap() == px);
        assert!(write_png(&p, 3, 2, &[0; 5]).is_err());
        assert!(read_png(&dir.join("none.png")).is_err());
        let big = Pixels { w: 100, h: 40, rgba: vec![7; 100 * 40 * 4] }.shrunk(32);
        assert_eq!((big.w, big.h, big.rgba.len()), (25, 10, 25 * 10 * 4));
        let _ = std::fs::remove_dir_all(dir);
    }
}
