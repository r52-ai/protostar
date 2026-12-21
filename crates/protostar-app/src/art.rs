// SPDX-License-Identifier: MIT OR Apache-2.0
//! The lessons' pictures. The built-in lessons' come with the app; a lesson
//! file holds none, so an installed one's are rendered here from its comp,
//! one at a time on a thread of their own, when they are first seen.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use base64::Engine as _;
use egui::{ColorImage, TextureHandle};
use protostar_commands::library::{Edition, Package, proof};
use protostar_io::flat::FlatImage;

include!(concat!(env!("OUT_DIR"), "/pictures.rs"));

/// The longest side of a picture, in pixels.
const SIZE: u32 = 640;
/// How many rendered pictures are held at most.
const MOST: usize = 96;

/// An edition, by id or digest, and one of its pictures.
type Key = (String, String);

enum Slot {
    Waiting,
    Ready(TextureHandle),
    /// It can't be shown.
    None,
}

#[derive(Default)]
pub struct Art {
    slots: HashMap<Key, (Slot, u64)>,
    queue: VecDeque<(Key, Arc<Package>)>,
    running: Option<(Key, Receiver<Option<ColorImage>>)>,
}

impl std::fmt::Debug for Art {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Art").field("slots", &self.slots.len()).finish_non_exhaustive()
    }
}

/// A picture file's pixels, for egui.
fn decode(name: &str, bytes: &[u8]) -> Option<ColorImage> {
    let img = FlatImage::decode(Path::new(name), bytes).ok()?;
    let [r, g, b] = [0, 1, 2].map(|i| img.planes.get(i).map(|p| p.samples.as_slice()));
    let (r, g, b) = (r?, g?, b?);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255 after the clamp")]
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let rgb: Vec<u8> = (0..r.len()).flat_map(|i| [byte(r[i]), byte(g[i]), byte(b[i])]).collect();
    Some(ColorImage::from_rgb([img.width as usize, img.height as usize], &rgb))
}

fn render(p: &Package, file: &str) -> Option<ColorImage> {
    let made = proof::picture(p, file, SIZE).ok()?;
    let bytes = base64::prelude::BASE64_STANDARD.decode(made["png"].as_str()?).ok()?;
    decode("picture.png", &bytes)
}

impl Art {
    /// A lesson's picture, if it is here by now.
    pub fn get(&mut self, ctx: &egui::Context, lesson: &Edition, file: &str) -> Option<TextureHandle> {
        let name = lesson.package().map_or_else(|| lesson.id().to_owned(), |p| p.digest.clone());
        let key = (name, file.to_owned());
        let now = ctx.cumulative_pass_nr();
        if !self.slots.contains_key(&key) {
            let slot = match lesson.package() {
                Some(p) => {
                    self.queue.push_back((key.clone(), Arc::clone(p)));
                    Slot::Waiting
                }
                None => {
                    let found = PICTURES.iter().find(|(l, f, _)| *l == lesson.id() && *f == file);
                    let made = found.and_then(|(_, f, bytes)| decode(f, bytes));
                    made.map_or(Slot::None, |i| Slot::Ready(load(ctx, &key, i)))
                }
            };
            self.slots.insert(key.clone(), (slot, now));
        }
        self.work(ctx);
        let (slot, used) = self.slots.get_mut(&key)?;
        *used = now;
        if let Slot::Ready(t) = slot { Some(t.clone()) } else { None }
    }

    /// Whether a picture is still being made.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.running.is_some() || !self.queue.is_empty()
    }

    fn work(&mut self, ctx: &egui::Context) {
        if let Some((key, rx)) = &self.running {
            let slot = match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(Some(i)) => Slot::Ready(load(ctx, key, i)),
                Ok(None) | Err(TryRecvError::Disconnected) => Slot::None,
            };
            if let Some((s, _)) = self.slots.get_mut(key) {
                *s = slot;
            }
            self.running = None;
            self.let_go();
        }
        if let Some((key, p)) = self.queue.pop_front() {
            let (tx, rx) = channel();
            let (file, ctx) = (key.1.clone(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(render(&p, &file));
                ctx.request_repaint();
            });
            self.running = Some((key, rx));
        }
    }

    /// Drops the pictures not seen for longest, past the most that are held.
    fn let_go(&mut self) {
        while self.slots.len() > MOST {
            let ready = self.slots.iter().filter(|(_, (s, _))| !matches!(s, Slot::Waiting));
            let Some(oldest) = ready.min_by_key(|(_, (_, used))| *used).map(|(k, _)| k.clone()) else { return };
            self.slots.remove(&oldest);
        }
    }
}

fn load(ctx: &egui::Context, key: &Key, i: ColorImage) -> TextureHandle {
    ctx.load_texture(format!("lesson {} {}", key.0, key.1), i, egui::TextureOptions::LINEAR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_decode() {
        assert!(PICTURES.len() >= 30);
        for (l, f, bytes) in PICTURES {
            let img = decode(f, bytes).unwrap_or_else(|| panic!("{l}/{f}"));
            assert!(img.width() > 0, "{l}/{f}");
        }
    }
}
