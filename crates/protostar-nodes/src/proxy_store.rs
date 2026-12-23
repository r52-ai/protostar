// SPDX-License-Identifier: MIT OR Apache-2.0
//! Optional machine-local Read proxies. Only the writer maintains the index,
//! owns the directory lock and removes entries. Render workers can read a
//! committed tile independently and never have to wait for a cache write.

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::SystemTime;

use protostar_engine::{Plane, Tile, geom::TILE_PIXELS};
use xxhash_rust::xxh3::xxh3_128;

const PLANE: usize = TILE_PIXELS * 16;
pub(crate) const MAX_LAYERS: usize = 4;
const QUEUE_BYTES: usize = 64 << 20;
const MAGIC: &[u8; 8] = b"PSPROX01";

#[derive(Debug, Clone, Default)]
pub struct Status {
    pub ready: bool,
    pub busy: bool,
    pub bytes: u64,
    pub queued: usize,
    pub hits: u64,
    pub misses: u64,
    pub writes: u64,
    pub skipped: u64,
    pub error: Option<String>,
    generation: u64,
}

#[derive(Debug, Clone)]
pub struct ProxyStore(Arc<Control>);

#[derive(Debug)]
struct Control {
    dir: PathBuf,
    status: Arc<Mutex<Status>>,
    tx: mpsc::Sender<Job>,
    worker: Option<std::thread::JoinHandle<()>>,
}

enum Job {
    Configure { generation: u64, budget: u64, purge: bool },
    Save { generation: u64, key: u128, bytes: Box<[u8]> },
    Stop,
}

fn lock(state: &Mutex<Status>) -> MutexGuard<'_, Status> {
    state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Drop for Control {
    fn drop(&mut self) {
        let _ = self.tx.send(Job::Stop);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl ProxyStore {
    /// Creating a handle never touches the filesystem. The desktop application
    /// supplies a dedicated local folder, independent of the open document.
    pub fn new(dir: PathBuf) -> io::Result<Self> {
        if !dir.is_absolute() {
            return Err(io::Error::other("The proxy folder must be absolute"));
        }
        let status = Arc::new(Mutex::new(Status::default()));
        let (tx, rx) = mpsc::channel();
        let state = status.clone();
        let root = dir.clone();
        let worker =
            std::thread::Builder::new().name("proxy writer".into()).spawn(move || writer(&root, &state, rx))?;
        Ok(Self(Arc::new(Control { dir, status, tx, worker: Some(worker) })))
    }

    pub fn folder(&self) -> &Path {
        &self.0.dir
    }

    pub fn status(&self) -> Status {
        lock(&self.0.status).clone()
    }

    /// A zero budget turns off reads and writes but leaves existing files.
    pub fn set_budget(&self, bytes: u64) {
        self.configure(bytes, false);
    }

    /// Stop caching before clearing. In-flight renders keep their old token.
    pub fn purge(&self) {
        self.configure(0, true);
    }

    fn configure(&self, budget: u64, purge: bool) {
        let mut state = lock(&self.0.status);
        state.ready = false;
        state.busy = true;
        state.error = None;
        state.generation += 1;
        let generation = state.generation;
        if self.0.tx.send(Job::Configure { generation, budget, purge }).is_err() {
            state.error = Some("Proxy writer stopped".into());
            state.busy = false;
        }
    }

    pub(crate) fn generation(&self) -> Option<u64> {
        let state = lock(&self.0.status);
        state.ready.then_some(state.generation)
    }

    pub(crate) fn load(&self, generation: u64, key: u128, names: &[&str]) -> Option<Tile> {
        let path = self.0.dir.join(filename(key));
        let tile = decode(&path, key, names);
        let mut state = lock(&self.0.status);
        if !state.ready || state.generation != generation {
            return None;
        }
        if tile.is_some() {
            state.hits += 1;
        } else {
            state.misses += 1;
        }
        tile
    }

    pub(crate) fn save(&self, generation: u64, key: u128, tile: &Tile) {
        if !(1..=MAX_LAYERS).contains(&tile.layers.len()) || self.generation() != Some(generation) {
            return;
        }
        // Compress on the parallel render workers. A single serial encoder
        // cannot keep up with large batches of mostly transparent plates.
        let bytes = encode(key, tile).into_boxed_slice();
        let size = bytes.len();
        let mut state = lock(&self.0.status);
        if !state.ready || generation != state.generation {
            return;
        }
        if state.queued + size > QUEUE_BYTES {
            state.skipped += 1;
            return;
        }
        if self.0.tx.send(Job::Save { generation, key, bytes }).is_ok() {
            state.queued += size;
        } else {
            state.ready = false;
            state.error = Some("Proxy writer stopped".into());
        }
    }
}

fn filename(key: u128) -> String {
    format!("ps-{key:032x}.tile")
}

fn encode(key: u128, tile: &Tile) -> Vec<u8> {
    // BTreeMap order is the same as the sorted layer names in the key.
    let mut combined = Vec::new();
    let raw: &[u8] = if tile.layers.len() == 1 {
        bytemuck::cast_slice(&tile.layers.first_key_value().unwrap().1.px)
    } else {
        combined.reserve(PLANE * tile.layers.len());
        for plane in tile.layers.values() {
            combined.extend_from_slice(bytemuck::cast_slice(&plane.px));
        }
        &combined
    };
    let mut bytes = Vec::from(MAGIC.as_slice());
    bytes.extend_from_slice(&key.to_le_bytes());
    bytes.extend_from_slice(&xxh3_128(raw).to_le_bytes());
    bytes.extend_from_slice(&lz4_flex::block::compress(raw));
    bytes
}

fn decode(path: &Path, key: u128, names: &[&str]) -> Option<Tile> {
    // All allocation sizes come from the render request. Never trust a
    // length from disk, even after a successful write in a prior session.
    if !(1..=MAX_LAYERS).contains(&names.len()) {
        return None;
    }
    let len = names.len() * PLANE;
    let max = 40 + lz4_flex::block::get_maximum_output_size(len);
    let file = File::open(path).ok()?;
    let size = usize::try_from(file.metadata().ok()?.len()).ok()?;
    if !(41..=max).contains(&size) {
        return None;
    }
    let mut bytes = vec![0; size];
    file.take(size as u64).read_exact(&mut bytes).ok()?;
    if &bytes[..8] != MAGIC || bytes[8..24] != key.to_le_bytes() {
        return None;
    }
    let unpack = |dst: &mut [u8]| {
        if lz4_flex::block::decompress_into(&bytes[40..], dst).ok()? != len
            || bytes[24..40] != xxh3_128(dst).to_le_bytes()
        {
            return None;
        }
        Some(())
    };
    let mut tile = Tile::default();
    if let [name] = names {
        let mut plane = Plane::zero();
        unpack(bytemuck::cast_slice_mut(&mut plane.px))?;
        tile.layers.insert((*name).into(), Arc::new(plane));
        return Some(tile);
    }
    let mut raw = vec![0; len];
    unpack(&mut raw)?;
    for (name, samples) in names.iter().zip(raw.as_chunks::<PLANE>().0) {
        let mut plane = Plane::zero();
        bytemuck::cast_slice_mut(&mut plane.px).copy_from_slice(samples);
        tile.layers.insert((*name).into(), Arc::new(plane));
    }
    Some(tile)
}

struct Index {
    _owner: File,
    dir: PathBuf,
    budget: u64,
    bytes: u64,
    entries: HashMap<u128, (SystemTime, u64)>,
    oldest: BTreeSet<(SystemTime, u128)>,
}

impl Index {
    fn open(dir: &Path, budget: u64) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        if !dir.symlink_metadata()?.is_dir() {
            return Err(io::Error::other("Invalid proxy folder"));
        }
        let owner =
            File::options().create(true).truncate(false).read(true).write(true).open(dir.join("writer.lock"))?;
        owner.try_lock().map_err(|_| io::Error::other("Proxy folder in use or unavailable"))?;
        let mut index = Self {
            _owner: owner,
            dir: dir.to_path_buf(),
            budget,
            bytes: 0,
            entries: HashMap::new(),
            oldest: BTreeSet::new(),
        };
        for item in fs::read_dir(dir)? {
            let item = item?;
            if !item.file_type()?.is_file() {
                continue;
            }
            let name = item.file_name();
            let Some(name) = name.to_str() else { continue };
            if name
                .strip_prefix("ps-writing-")
                .and_then(|s| s.strip_suffix(".part"))
                .is_some_and(|s| s.len() == 12 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
            {
                // A previous writer exited before publication.
                fs::remove_file(item.path())?;
                continue;
            }
            let Some(key) = name
                .strip_prefix("ps-")
                .and_then(|s| s.strip_suffix(".tile"))
                .and_then(|s| u128::from_str_radix(s, 16).ok())
            else {
                continue;
            };
            if name == filename(key) {
                let meta = item.metadata()?;
                index.track(key, meta.modified()?, meta.len());
            }
        }
        index.trim(0)?;
        Ok(index)
    }

    fn track(&mut self, key: u128, when: SystemTime, size: u64) {
        self.entries.insert(key, (when, size));
        self.oldest.insert((when, key));
        self.bytes += size;
    }

    fn remove(&mut self, key: u128) -> io::Result<()> {
        if let Some(&(when, size)) = self.entries.get(&key) {
            match fs::remove_file(self.dir.join(filename(key))) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            self.entries.remove(&key);
            self.oldest.remove(&(when, key));
            self.bytes -= size;
        }
        Ok(())
    }

    fn trim(&mut self, incoming: u64) -> io::Result<()> {
        while self.budget == 0 || self.bytes > self.budget.saturating_sub(incoming) {
            let Some(&(_, key)) = self.oldest.first() else { break };
            self.remove(key)?;
        }
        Ok(())
    }

    fn publish(&mut self, key: u128, bytes: &[u8]) -> io::Result<bool> {
        let size = bytes.len() as u64;
        if size > self.budget {
            return Ok(false);
        }
        // A miss on an indexed entry means it was removed or failed validation.
        self.remove(key)?;
        self.trim(size)?;
        let mut tmp =
            tempfile::Builder::new().prefix("ps-writing-").rand_bytes(12).suffix(".part").tempfile_in(&self.dir)?;
        tmp.write_all(bytes)?;
        tmp.persist_noclobber(self.dir.join(filename(key))).map_err(|e| e.error)?;
        self.track(key, SystemTime::now(), size);
        Ok(true)
    }
}

fn writer(dir: &Path, status: &Mutex<Status>, rx: mpsc::Receiver<Job>) {
    let mut index = None;
    for job in rx {
        match job {
            Job::Stop => break,
            Job::Configure { generation, budget, purge } => {
                // Release the previous lock before rescanning for a new limit.
                drop(index.take());
                let result = if budget != 0 || purge { Index::open(dir, budget).map(Some) } else { Ok(None) };
                let mut state = lock(status);
                if state.generation != generation {
                    continue;
                }
                state.busy = false;
                match result {
                    Ok(Some(i)) => {
                        state.bytes = i.bytes;
                        if budget != 0 {
                            index = Some(i);
                            state.ready = true;
                        }
                    }
                    Ok(None) => {}
                    Err(e) => state.error = Some(e.to_string()),
                }
            }
            Job::Save { generation, key, bytes } => {
                let size = bytes.len();
                let active = {
                    let state = lock(status);
                    state.ready && state.generation == generation
                };
                let result = index.as_mut().filter(|_| active).map(|i| i.publish(key, &bytes));
                let mut state = lock(status);
                state.queued -= size;
                if let Some(index) = &index {
                    state.bytes = index.bytes;
                }
                match result {
                    Some(Ok(true)) => state.writes += 1,
                    Some(Err(e)) if state.generation == generation => {
                        state.error = Some(e.to_string());
                        state.ready = false;
                    }
                    _ => state.skipped += 1,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one() -> Tile {
        let mut plane = Plane::zero();
        plane.px[0] = [-0., f32::from_bits(0xffaa1234), f32::INFINITY, -2.];
        Tile { layers: [("rgba".to_owned(), Arc::new(plane))].into() }
    }

    fn wait(cache: &ProxyStore) -> Status {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let s = cache.status();
            if !s.busy && s.queued == 0 {
                return s;
            }
            assert!(std::time::Instant::now() < until, "{s:?}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn validates_key_length_checksum_and_exact_float_bits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("proxy");
        let tile = one();
        let mut bytes = encode(45, &tile);
        fs::write(&path, &bytes).unwrap();
        let read = |key| decode(&path, key, &["rgba"]);
        let got = read(45).unwrap();
        assert_eq!(got.layers["rgba"].px[0].map(f32::to_bits), tile.layers["rgba"].px[0].map(f32::to_bits));
        assert!(read(46).is_none());
        assert!(decode(&path, 45, &["rgba", "depth"]).is_none());
        bytes[25] ^= 1;
        fs::write(&path, &bytes).unwrap();
        assert!(read(45).is_none());
        fs::write(&path, &bytes[..41]).unwrap();
        assert!(read(45).is_none());
        fs::write(&path, b"").unwrap();
        assert!(read(45).is_none());
    }

    #[test]
    fn quota_writer_exclusion_and_purge_are_scoped_to_owned_tiles() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("cache");
        let cache = ProxyStore::new(root.clone()).unwrap();
        assert!(!root.exists());
        let tile = one();
        let len = encode(1, &tile).len() as u64;
        cache.set_budget(len);
        assert!(wait(&cache).ready);
        let other = ProxyStore::new(root.clone()).unwrap();
        other.set_budget(len);
        assert!(wait(&other).error.is_some());
        let generation = cache.generation().unwrap();
        cache.save(generation, 1, &tile);
        assert_eq!(wait(&cache).bytes, len);
        cache.save(generation, 2, &tile);
        assert_eq!(wait(&cache).bytes, len);
        assert!(!root.join(filename(1)).exists());
        assert!(root.join(filename(2)).is_file());
        fs::write(root.join("other.tile"), b"keep").unwrap();
        fs::write(root.join("ps-writing-000000000000.part"), b"incomplete").unwrap();
        cache.set_budget(0);
        assert!(!wait(&cache).ready);
        assert!(root.join(filename(2)).is_file());
        cache.set_budget(len);
        assert_eq!(wait(&cache).bytes, len);
        assert!(!root.join("ps-writing-000000000000.part").exists());
        let active = cache.generation().unwrap();
        cache.save(active, 3, &tile);
        cache.purge();
        cache.save(active, 4, &tile);
        assert_eq!(wait(&cache).bytes, 0);
        assert!(root.join("other.tile").is_file());
        assert!((1..=4).all(|k| !root.join(filename(k)).exists()));
        cache.set_budget(1);
        assert!(wait(&cache).ready);
        cache.save(cache.generation().unwrap(), 5, &tile);
        assert_eq!(wait(&cache).bytes, 0);
    }
}
