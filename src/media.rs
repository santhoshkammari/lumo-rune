//! Media on Lumo's own chat surfaces: bounded thumbnails, a per-thread gallery and a lightbox.
//! The cache is keyed by a stable source id, not an address, so scrolling re-renders reuse decoded
//! handles instead of refetching and redecoding the same bytes.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

use rune::{Color, El, Image, ImageCache, Key, KeyEvent, SurfaceFit, Tx, Waker, el, text};
use rune_kit::{Kit, Preview, glyphs};

use crate::State;

/// Maximum logical side (points) for a gallery thumbnail. At 2x this stays within Rune's shared
/// atlas shelf pages instead of allocating standalone full-resolution GPU pages.
pub const THUMB_MAX_PT: f32 = 480.0;
/// Maximum decoded CPU pixel bytes kept in the thumbnail cache.
pub const PIXEL_BUDGET: usize = 48 << 20;
/// Maximum encoded source bytes kept for re-decode after pixel eviction.
pub const BYTE_BUDGET: usize = 24 << 20;
/// Cap on auxiliary metadata caches.
pub const MAX_META_ENTRIES: usize = 512;

/// What a chat image may be: the MIME types Rune's image cache decodes. Other types show as a
/// named chip or alt text, never a blank box.
pub fn decodable(mime: &str) -> bool {
    let essence = mime.split(';').next().unwrap_or("").trim();
    matches!(
        essence.to_ascii_lowercase().as_str(),
        "image/png"
            | "image/apng"
            | "image/jpeg"
            | "image/jpg"
            | "image/gif"
            | "image/webp"
            | "image/avif"
            | "image/bmp"
            | "image/x-icon"
            | "image/vnd.microsoft.icon"
            | "image/svg+xml"
    )
}

/// The MIME a local image path or a data URL claims to be.
pub fn mime_for(src: &str) -> String {
    if let Some(head) = src.strip_prefix("data:") {
        let mime = head.split([',', ';']).next().unwrap_or("");
        return mime.to_ascii_lowercase();
    }
    let clean = src.strip_prefix("file://").unwrap_or(src);
    let path = clean.split(['?', '#']).next().unwrap_or(clean);
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "apng" => "image/apng",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" | "svgz" => "image/svg+xml",
        _ => "",
    }
    .to_string()
}

/// Whether a source name decodes at all.
pub fn decodable_src(src: &str) -> bool {
    decodable(&mime_for(src))
}

/// A stable id for an image source. Unlike a bytes address, it survives re-render: a body read
/// again while the viewer shows it finds the same cache entry and the same matched element.
pub fn identity(src: &str) -> String {
    let raw = src.trim();
    let clean = raw.strip_prefix("file://").unwrap_or(raw);
    let mut h = Fnv::default();
    clean.hash(&mut h);
    format!("{:016x}", h.finish())
}

#[derive(Default)]
struct Fnv(u64);

impl Hasher for Fnv {
    fn finish(&self) -> u64 { self.0 }
    fn write(&mut self, bytes: &[u8]) {
        let mut h = if self.0 == 0 { 0xcbf29ce484222325 } else { self.0 };
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x100000001b3);
        }
        self.0 = h;
    }
}

/// The shared-element id of the indexth image in a gallery keyed key: its place, not its
/// bytes address, which changes when a message is read again.
pub fn gallery_id(key: &str, index: usize) -> String {
    format!("{key}:{index}")
}

/// Fit w x h inside max_w x max_h points, keeping some minimum tile size.
pub fn fit(w: f32, h: f32, max_w: f32, max_h: f32) -> (f32, f32) {
    let k = (max_w / w.max(1.0)).min(max_h / h.max(1.0)).min(1.0);
    ((w * k).max(24.0), (h * k).max(24.0))
}

/// Device pixels matching Rune's ImageCache::load_scaled.
pub fn target_px(size_pt: f32, scale: f32) -> u32 {
    let raw = size_pt * scale;
    if !raw.is_finite() || raw <= 1.0 { 1 } else { raw.ceil().clamp(1.0, 8192.0) as u32 }
}

/// Decoded RGBA8 plus mip-chain weight for an image downscaled to fit max_px square. Header
/// dimensions are available before decode, so a budget check never has to wait for pixels.
pub fn scaled_weight(size: Option<[u32; 2]>, max_px: u32) -> usize {
    let Some([w, h]) = size else {
        let side = max_px.min(512) as usize;
        return (side * side * 16 / 3).max(64 * 1024);
    };
    let longest = w.max(h);
    let (nw, nh) = if max_px == 0 || longest <= max_px {
        (w as usize, h as usize)
    } else if w >= h {
        let nh = ((f64::from(h) * f64::from(max_px)) / f64::from(w)).round().clamp(1.0, f64::from(max_px)) as usize;
        (max_px as usize, nh)
    } else {
        let nw = ((f64::from(w) * f64::from(max_px)) / f64::from(h)).round().clamp(1.0, f64::from(max_px)) as usize;
        (nw, max_px as usize)
    };
    (nw.saturating_mul(nh).saturating_mul(16) / 3).max(4096)
}

/// The image's upright header dimensions, without decoding its pixels.
pub fn dimensions(bytes: &[u8]) -> Option<[u32; 2]> {
    use image::ImageDecoder;
    use image::metadata::Orientation::{Rotate90, Rotate90FlipH, Rotate270, Rotate270FlipH};
    let mut decoder = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format().ok()?.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    let turned = matches!(decoder.orientation(), Ok(Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH));
    (w > 0 && h > 0).then_some(if turned { [h, w] } else { [w, h] })
}

/// A tile's position and size: x, y, w, h inside a gallery block.
pub type Tile = [f32; 4];

/// Width the row heights are drawn for; a wider block scales them up.
const BENTO_BASE: f32 = 360.0;
const BENTO_MAX_ROW: f32 = 420.0;
const BENTO_GAP: f32 = 4.0;

/// Bento layout for images whose own sizes (points, already fit) are sizes, in a block width
/// wide. One image keeps its shape; several are justified into rows, three as a hero and a pair.
pub fn bento(sizes: &[(f32, f32)], width: f32) -> ((f32, f32), Vec<Tile>) {
    let aspect = |&(w, h): &(f32, f32)| (w / h.max(1.0)).clamp(0.4, 2.5);
    let aspects: Vec<f32> = sizes.iter().map(aspect).collect();
    let block = Block { width: width.max(BENTO_BASE) };
    match sizes {
        [] => ((0.0, 0.0), Vec::new()),
        [(w, h)] => ((*w, *h), vec![[0.0, 0.0, *w, *h]]),
        [_, _, _] => block.hero(&aspects),
        _ => {
            let mut tiles = Vec::new();
            let mut y = 0.0;
            for (start, n) in bento_rows(aspects.len()) {
                let h = block.justified(&aspects[start..start + n], y, &mut tiles);
                y += h + BENTO_GAP;
            }
            ((block.width, y - BENTO_GAP), tiles)
        }
    }
}

/// Row lengths for n images: threes, with a pair or two first so no row is left alone.
fn bento_rows(n: usize) -> Vec<(usize, usize)> {
    let pairs = match n % 3 { _ if n <= 2 => 1, 0 => 0, 1 => 2, _ => 1 };
    let mut out = Vec::new();
    let mut at = 0;
    for _ in 0..pairs.min(n / 2) {
        out.push((at, 2));
        at += 2;
    }
    while at < n {
        let take = (n - at).min(3);
        out.push((at, take));
        at += take;
    }
    out
}

struct Block { width: f32 }

impl Block {
    fn h(&self, at_base: f32) -> f32 {
        (at_base * self.width / BENTO_BASE).min(BENTO_MAX_ROW)
    }

    fn justified(&self, aspects: &[f32], y: f32, out: &mut Vec<Tile>) -> f32 {
        let room = self.width - BENTO_GAP * (aspects.len() - 1) as f32;
        let sum: f32 = aspects.iter().sum();
        let ceiling = self.h(if aspects.len() == 2 { 240.0 } else { 170.0 });
        let h = (room / sum).clamp(self.h(96.0), ceiling).round();
        let mut x = 0.0;
        for (i, a) in aspects.iter().enumerate() {
            let w = if i + 1 == aspects.len() { self.width - x } else { (room * a / sum).round() };
            out.push([x, y, w, h]);
            x += w + BENTO_GAP;
        }
        h
    }

    fn hero(&self, a: &[f32]) -> ((f32, f32), Vec<Tile>) {
        if a[0] < 1.0 {
            let h = self.h(280.0).round();
            let big = (h * a[0]).clamp(self.width * 0.5, self.width * 0.62).round();
            let (x, w, half) = (big + BENTO_GAP, self.width - big - BENTO_GAP, ((h - BENTO_GAP) / 2.0).round());
            ((self.width, h), vec![[0.0, 0.0, big, h], [x, 0.0, w, half], [x, half + BENTO_GAP, w, h - half - BENTO_GAP]])
        } else {
            let top = (self.width / a[0]).clamp(self.h(150.0), self.h(220.0)).round();
            let mut tiles = vec![[0.0, 0.0, self.width, top]];
            let below = self.justified(&a[1..], top + BENTO_GAP, &mut tiles);
            ((self.width, top + BENTO_GAP + below), tiles)
        }
    }
}

// ---------------------------------------------------------------------------
// Remote-source fetcher. A single LIFO worker makes the newest image land first.

/// Where a source's bytes are in the fetch lifecycle.
#[derive(Clone, Debug, PartialEq)]
pub enum Fetched {
    Loading,
    Ready(Arc<[u8]>),
    Failed(String),
}

/// Where remote bytes come from. Succeeded bytes are cached; failures can be retried.
pub type Fetch = Arc<dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync>;

type FetchQueue = (Mutex<Vec<String>>, Condvar);

#[derive(Default)]
enum FetcherState {
    #[default]
    Unset,
    Ready { fetch: Fetch },
    Running { fetch: Fetch, queue: Arc<FetchQueue> },
}

enum FetcherEvent {
    SetFetch(Fetch),
    Start(Arc<FetchQueue>),
}

fn step_fetcher(state: FetcherState, event: FetcherEvent) -> FetcherState {
    match (state, event) {
        (_, FetcherEvent::SetFetch(fetch)) => FetcherState::Ready { fetch },
        (FetcherState::Ready { fetch }, FetcherEvent::Start(queue)) => FetcherState::Running { fetch, queue },
        (state, FetcherEvent::Start(_)) => state,
    }
}

#[derive(Default)]
struct Media {
    fetcher: RefCell<FetcherState>,
    state: Arc<Mutex<HashMap<String, Fetched>>>,
    landed: Arc<AtomicBool>,
}

impl Media {
    fn set_fetch(&mut self, fetch: Fetch) {
        let prev = std::mem::take(&mut *self.fetcher.borrow_mut());
        *self.fetcher.borrow_mut() = step_fetcher(prev, FetcherEvent::SetFetch(fetch));
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, v| !matches!(v, Fetched::Loading));
    }

    fn get(&self, id: &str, waker: Option<&Waker>) -> Fetched {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = state.get(id) {
            return f.clone();
        }
        let fetch = match &*self.fetcher.borrow() {
            FetcherState::Unset => return Fetched::Failed("no image source".into()),
            FetcherState::Ready { fetch } | FetcherState::Running { fetch, .. } => fetch.clone(),
        };
        state.insert(id.to_owned(), Fetched::Loading);
        drop(state);
        let queue = {
            let mut f = self.fetcher.borrow_mut();
            if let FetcherState::Running { queue, .. } = &*f {
                queue.clone()
            } else {
                let q = Arc::new((Mutex::new(Vec::new()), Condvar::new()));
                let wake = waker.cloned().unwrap_or_else(|| Arc::new(|| {}));
                spawn_fetcher(Arc::downgrade(&q), self.state.clone(), self.landed.clone(), fetch, wake);
                let prev = std::mem::take(&mut *f);
                *f = step_fetcher(prev, FetcherEvent::Start(q.clone()));
                q
            }
        };
        queue.0.lock().unwrap_or_else(|e| e.into_inner()).push(id.to_owned());
        queue.1.notify_one();
        Fetched::Loading
    }

    fn forget(&self, id: &str) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }

    /// Whether bytes landed since the last call, so a loading tile turns into its picture.
    fn poll(&self) -> bool {
        self.landed.swap(false, Ordering::AcqRel)
    }
}

fn spawn_fetcher(
    queue: Weak<FetchQueue>,
    state: Arc<Mutex<HashMap<String, Fetched>>>,
    landed: Arc<AtomicBool>,
    fetch: Fetch,
    wake: Waker,
) {
    if let Err(e) = std::thread::Builder::new().name("lumo-media".into()).spawn(move || loop {
        let Some(q) = queue.upgrade() else { return };
        let next = {
            let mut stack = q.0.lock().unwrap_or_else(|e| e.into_inner());
            if stack.is_empty() {
                stack = match q.1.wait_timeout(stack, Duration::from_secs(1)) {
                    Ok((g, _)) => g,
                    Err(e) => e.into_inner().0,
                };
            }
            stack.pop()
        };
        drop(q);
        let Some(id) = next else { continue };
        let result = match fetch(&id) {
            Ok(bytes) => Fetched::Ready(bytes.into()),
            Err(e) => Fetched::Failed(e),
        };
        state.lock().unwrap_or_else(|e| e.into_inner()).insert(id, result);
        landed.store(true, Ordering::Release);
        wake();
    }) {
        eprintln!("media fetcher: {e}");
    }
}

/// Reads a local path or fetches an http(s) URL on the worker thread.
fn default_fetch() -> Fetch {
    Arc::new(|src: &str| {
        if src.starts_with("http://") || src.starts_with("https://") {
            let mut res = ureq::get(src).call().map_err(|e| e.to_string())?;
            res.body_mut()
                .read_to_vec()
                .map_err(|e| e.to_string())
        } else {
            let path = local_path(src).ok_or_else(|| "unsupported image source".to_string())?;
            std::fs::read(path).map_err(|e| e.to_string())
        }
    })
}

/// The local path a file source names, if it names one.
pub fn local_path(src: &str) -> Option<PathBuf> {
    let raw = src.strip_prefix("file://").unwrap_or(src);
    if raw.starts_with("http://") || raw.starts_with("https://") || raw.starts_with("data:") || raw.starts_with("lumo:") {
        return None;
    }
    let path = match raw.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(rest),
        None => PathBuf::from(raw),
    };
    path.is_absolute().then_some(path)
}

/// A short name for an image, shown as its alt text and in a failed chip.
pub fn name(src: &str) -> String {
    let clean = src.split(['?', '#']).next().unwrap_or(src);
    Path::new(clean)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Image".to_string())
}

// ---------------------------------------------------------------------------
// Byte-budgeted, stable-id thumbnail cache.

struct Thumb {
    image: Image,
    max_px: u32,
    weight: usize,
    last_used: u64,
}

struct Source {
    bytes: Arc<[u8]>,
    last_used: u64,
}

trait Evictable {
    fn weight(&self) -> usize;
    fn last_used(&self) -> u64;
}

impl Evictable for Thumb {
    fn weight(&self) -> usize { self.weight }
    fn last_used(&self) -> u64 { self.last_used }
}

impl Evictable for Source {
    fn weight(&self) -> usize { self.bytes.len() }
    fn last_used(&self) -> u64 { self.last_used }
}

/// Evicts least-recently-used entries until the map fits budget, returning their keys.
fn evict_lru<K: Eq + Hash + Clone, V: Evictable>(map: &mut HashMap<K, V>, budget: usize) -> Vec<K> {
    let mut total: usize = map.values().map(Evictable::weight).sum();
    if total <= budget {
        return Vec::new();
    }
    let mut oldest: Vec<(K, u64, usize)> = map.iter().map(|(k, v)| (k.clone(), v.last_used(), v.weight())).collect();
    oldest.sort_by_key(|entry| entry.1);
    let mut evicted = Vec::new();
    for (key, _, weight) in oldest {
        if total <= budget {
            break;
        }
        if map.remove(&key).is_some() {
            total = total.saturating_sub(weight);
            evicted.push(key);
        }
    }
    evicted
}

#[derive(Default)]
pub struct MediaStore {
    waker: Option<Waker>,
    cache: RefCell<Option<Arc<ImageCache>>>,
    /// Decoded thumbnails by stable source id, bounded by PIXEL_BUDGET.
    thumbs: RefCell<HashMap<String, Thumb>>,
    /// Encoded bytes kept after pixel eviction, so re-decoding does not refetch.
    sources: RefCell<HashMap<String, Source>>,
    sizes: RefCell<HashMap<String, Option<[u32; 2]>>>,
    failed: RefCell<Vec<String>>,
    tick: Cell<u64>,
    media: Media,
}

thread_local! {
    static STORE: RefCell<MediaStore> = RefCell::new(MediaStore::default());
    /// The matched id of the image in the viewer, so its thumbnail leaves the tree while open.
    static OPEN_ID: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The shared-element id of the open image, if any.
pub fn open_id() -> Option<String> {
    OPEN_ID.with(|id| id.borrow().clone())
}

fn set_open_id(id: Option<String>) {
    OPEN_ID.with(|cell| *cell.borrow_mut() = id);
}

impl MediaStore {
    /// Starts the decoder and the remote fetcher. Call once from app setup.
    pub fn setup(waker: Waker) {
        STORE.with(|cell| {
            {
                let store = cell.borrow();
                *store.cache.borrow_mut() = Some(Arc::new(ImageCache::new(waker.clone())));
            }
            let mut store = cell.borrow_mut();
            store.waker = Some(waker);
            store.media.set_fetch(default_fetch());
        });
    }

    fn next_tick(&self) -> u64 {
        let t = self.tick.get().wrapping_add(1);
        self.tick.set(t);
        t
    }

    fn cache(&self) -> Option<Arc<ImageCache>> {
        self.cache.borrow().clone()
    }

    /// Encoded bytes for a source: cached, read locally, or fetched on the worker.
    fn bytes(&self, src: &str) -> Option<Arc<[u8]>> {
        let id = identity(src);
        if let Some(source) = self.sources.borrow_mut().get_mut(&id) {
            source.last_used = self.next_tick();
            return Some(source.bytes.clone());
        }
        let bytes: Arc<[u8]> = if let Some(path) = local_path(src) {
            std::fs::read(path).ok()?.into()
        } else {
            match self.media.get(&id, self.waker.as_ref()) {
                Fetched::Ready(bytes) => bytes,
                _ => return None,
            }
        };
        self.sources.borrow_mut().insert(id, Source { bytes: bytes.clone(), last_used: self.next_tick() });
        self.evict_bytes();
        Some(bytes)
    }

    fn size(&self, id: &str, bytes: &[u8]) -> Option<[u32; 2]> {
        if let Some(size) = self.sizes.borrow().get(id) {
            return *size;
        }
        let size = dimensions(bytes);
        let over_cap = self.sizes.borrow().len() > MAX_META_ENTRIES;
        if over_cap {
            self.sizes.borrow_mut().clear();
        }
        self.sizes.borrow_mut().insert(id.to_owned(), size);
        size
    }

    /// A decoded thumbnail, scaled to fit max_pt logical points. A cache hit is just a handle
    /// clone: no filesystem stat, no decode, no re-render churn while scrolling.
    pub fn thumb(&self, src: &str, max_pt: f32) -> Option<Image> {
        if !decodable_src(src) {
            return None;
        }
        let id = identity(src);
        let max_px = target_px(max_pt, 2.0);
        if let Some(thumb) = self.thumbs.borrow_mut().get_mut(&id)
            && thumb.max_px >= max_px
        {
            thumb.last_used = self.next_tick();
            return Some(thumb.image.clone());
        }
        let bytes = self.bytes(src)?;
        let size = self.size(&id, &bytes);
        let cache = self.cache()?;
        // load_mime ignores the size for rasters; load_scaled keeps each thumbnail inside the
        // pixel budget while SVGs rasterize directly at the size they draw.
        let image = if mime_for(src) == "image/svg+xml" {
            cache.load_mime(bytes.clone(), "image/svg+xml", max_pt, 2.0)
        } else {
            cache.load_scaled(bytes.clone(), max_pt, 2.0)
        };
        if image.error().is_some() {
            self.mark_failed(&id);
            return None;
        }
        let weight = scaled_weight(size, max_px);
        self.thumbs.borrow_mut().insert(
            id,
            Thumb { image: image.clone(), max_px, weight, last_used: self.next_tick() },
        );
        self.evict_pixels();
        Some(image)
    }

    /// Decodes the full-resolution image on demand for the viewer. It is not put in the
    /// thumbnail cache, so closing the viewer releases its large pixel buffer at once.
    pub fn full(&self, src: &str) -> Option<Image> {
        if !decodable_src(src) {
            return None;
        }
        let bytes = self.bytes(src)?;
        Some(self.cache()?.load_mime(bytes, &mime_for(src), 720.0, 2.0))
    }

    /// Natural pixel dimensions from the header, if known, for fit and zoom math.
    pub fn natural_size(&self, src: &str) -> Option<[u32; 2]> {
        let id = identity(src);
        if let Some(size) = self.sizes.borrow().get(&id).copied() {
            if size.is_some() {
                return size;
            }
        }
        self.thumb(src, THUMB_MAX_PT).and_then(|image| image.size())
    }

    /// The box a single thumbnail keeps while it loads: at most 320 x 240 points.
    pub fn thumbnail_size(&self, src: &str) -> (f32, f32) {
        self.natural_size(src)
            .map_or((160.0, 120.0), |[w, h]| fit(w as f32 / 2.0, h as f32 / 2.0, 320.0, 240.0))
    }

    fn mark_failed(&self, id: &str) {
        let mut failed = self.failed.borrow_mut();
        if failed.len() > MAX_META_ENTRIES {
            failed.clear();
        }
        if !failed.iter().any(|f| f == id) {
            failed.push(id.to_owned());
        }
    }

    /// A failed remote source is asked for again on the next render.
    pub fn retry(&self, src: &str) {
        let id = identity(src);
        self.failed.borrow_mut().retain(|f| f != &id);
        self.thumbs.borrow_mut().remove(&id);
        self.sources.borrow_mut().remove(&id);
        if src.starts_with("http://") || src.starts_with("https://") {
            self.media.forget(&id);
        }
    }

    pub fn fetched(&self, src: &str) -> Option<Fetched> {
        self.media.state.lock().unwrap_or_else(|e| e.into_inner()).get(&identity(src)).cloned()
    }

    /// Whether a remote fetch landed since the last call.
    pub fn poll(&self) -> bool {
        self.media.poll()
    }

    fn evict_pixels(&self) {
        evict_lru(&mut self.thumbs.borrow_mut(), PIXEL_BUDGET);
    }

    fn evict_bytes(&self) {
        evict_lru(&mut self.sources.borrow_mut(), BYTE_BUDGET);
    }
}

/// Media setup from the app; a cache hit must not refetch or redecode on scroll.
pub fn setup(waker: Waker) {
    MediaStore::setup(waker);
}

/// A decoded thumbnail for a source, from the app's shared media store.
pub fn thumb(src: &str, max_pt: f32) -> Option<Image> {
    STORE.with(|cell| cell.borrow().thumb(src, max_pt))
}

// ---------------------------------------------------------------------------
// The lightbox: a full-window preview with zoom, pan, close and arrow stepping.

/// The image open in the viewer, with its full-resolution promotion and its gallery.
pub struct Viewing {
    pub id: String,
    pub name: String,
    thumb: Image,
    full: Image,
    pub natural: Option<[u32; 2]>,
    pub strip: Vec<String>,
    pub at: usize,
}

impl Viewing {
    fn shown(&self) -> &Image {
        if self.full.is_ready() && self.full.error().is_none() { &self.full } else { &self.thumb }
    }
}

/// Opens src in the viewer, promoted to full resolution when its decode lands.
pub fn open(s: &mut State, src: &str, id: String, strip: Vec<String>, at: usize, tx: &mut Tx) {
    let pair = STORE.with(|cell| {
        let store = cell.borrow();
        let thumb = store.thumb(src, THUMB_MAX_PT)?;
        let full = store.full(src).unwrap_or_else(|| thumb.clone());
        let natural = store.natural_size(src);
        Some((thumb, full, natural))
    });
    let Some((thumb, full, natural)) = pair else { return };
    s.zoom.reset();
    set_open_id(Some(id.clone()));
    s.viewing = Some(Viewing {
        id,
        name: name(src),
        thumb,
        full,
        natural,
        strip,
        at,
    });
    tx.focus(rune_kit::image_zoom::CLOSE_KEY, false);
}

/// Opens an image from a thumbnail press (a strip of one).
pub fn open_image(s: &mut State, src: &str, id: String, tx: &mut Tx) {
    open(s, src, id, vec![src.to_owned()], 0, tx);
}

/// Opens the image at at in strip, as a gallery arrow does.
pub fn open_at(s: &mut State, strip: Vec<String>, at: usize, key: &str, tx: &mut Tx) {
    let Some(src) = strip.get(at).cloned() else { return };
    open(s, &src, gallery_id(key, at), strip, at, tx);
}

/// The viewer's zoom glide and a landed full-resolution decode.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let landed = STORE.with(|cell| cell.borrow().poll());
    let zoom = if s.zoom.gliding() { s.zoom.poll(now, tx) } else { false };
    landed || zoom
}

fn arrow(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let mods = ev.mods;
    if mods.cmd || mods.ctrl || mods.alt || mods.logo || !matches!(ev.key, Key::Left | Key::Right) {
        return false;
    }
    let Some((strip, at)) = s.viewing.as_ref().map(|v| (v.strip.clone(), v.at)) else { return true };
    let next = if ev.key == Key::Left { at.checked_sub(1) } else { (at + 1 < strip.len()).then_some(at + 1) };
    if let Some(at) = next {
        open_at(s, strip, at, "media", tx);
    }
    true
}

/// The viewer overlay: a scrim and a zoomable preview over the whole window.
pub fn viewer(s: &State, k: &Kit, cx: &rune::Cx<State>) -> Vec<El> {
    let Some(v) = &s.viewing else {
        set_open_id(None);
        return Vec::new();
    };
    let window = cx
        .layout_size(rune_kit::image_zoom::KEY)
        .or_else(|| cx.layout_size("zoomed"))
        .or_else(|| cx.layout_size("window"))
        .unwrap_or([1280.0, 820.0]);
    let scrim = rune_kit::scrim::<State>("media-viewer-scrim", |s: &mut State| s.viewing = None)
        .fill(Color::BLACK.alpha(0.72));
    let shown = v.shown();
    let natural = v
        .natural
        .or_else(|| shown.size())
        .map_or([1.0, 1.0], |[w, h]| [w as f32, h as f32]);
    let image = el()
        .key("media-viewer-image")
        .role("img")
        .label(v.name.clone())
        .matched(v.id.clone())
        .pixels_fit(shown.pixels(), SurfaceFit::Fill);
    let preview = Preview::new(|s: &mut State| &mut s.zoom, natural, image)
        .icons(&glyphs::MINUS, &glyphs::PLUS)
        .labels("Zoom out", "Fit", "Zoom in", "Close")
        .format_level(|n| format!("{n}%"))
        .on_close(|s: &mut State, _tx: &mut Tx| s.viewing = None)
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| arrow(s, ev, tx))
        .build(&s.zoom, k, window, cx.is_reduced_motion())
        .role("dialog")
        .label(v.name.clone());
    vec![scrim, preview]
}

// ---------------------------------------------------------------------------
// A per-thread gallery of ready, loading and failed tiles in a bento block.

enum TileState {
    Ready(Image),
    Loading,
    Failed,
}

/// A gallery of a thread's image sources, keyed uniquely in the window. Broken sources show a
/// named chip that retries on press instead of a blank box.
pub fn gallery(sources: &[String], key: &str, k: &Kit) -> Option<El> {
    let images: Vec<&String> = sources.iter().filter(|src| decodable_src(src)).collect();
    if images.is_empty() {
        return None;
    }
    let strip: Vec<String> = images.iter().map(|src| (*src).clone()).collect();
    let gallery_key = key.to_string();
    let mut tiles = Vec::new();
    let mut sizes = Vec::new();
    for (i, src) in images.iter().enumerate() {
        let state = STORE.with(|cell| cell.borrow().thumb(src, THUMB_MAX_PT));
        let tile = match state {
            Some(image) if image.error().is_none() => TileState::Ready(image),
            _ if STORE.with(|cell| cell.borrow().fetched(src)) == Some(Fetched::Loading) => TileState::Loading,
            _ => TileState::Failed,
        };
        sizes.push(if matches!(tile, TileState::Ready(_)) {
            STORE.with(|cell| cell.borrow().thumbnail_size(src))
        } else {
            (160.0, 120.0)
        });
        tiles.push((i, *src, tile));
    }
    let ((bw, bh), placed) = bento(&sizes, 360.0);
    let mut block = el().key(key).size(bw, bh);
    for ((i, src, state), [x, y, w, h]) in tiles.into_iter().zip(placed) {
        let tile = el().key(format!("{key}-{i}")).size(w, h).radius(10.0).fill(k.c.layer_01);
        let id = gallery_id(&gallery_key, i);
        let press_id = id.clone();
        let press_src = src.clone();
        let press_strip = strip.clone();
        let held = open_id().as_deref() == Some(id.as_str());
        let cell = match state {
            TileState::Ready(image) => tile
                .pixels_fit(image.pixels(), SurfaceFit::Fill)
                .matched(id)
                .opacity(if held { 0.0 } else { 1.0 })
                .cursor(rune::Cursor::ZoomIn)
                .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                    open(s, &press_src, press_id.clone(), press_strip.clone(), i, tx)
                }),
            TileState::Loading => tile.child(text("Loading").font(k.ty.small).color(k.c.text_faint)),
            TileState::Failed => {
                let label = name(src);
                let retry_src = src.clone();
                tile.cursor(rune::Cursor::Pointer)
                    .label(label.clone())
                    .child(text(label).font(k.ty.small).color(k.c.text_muted))
                    .on_press_tx(move |s: &mut State, _tx: &mut Tx| {
                        let _ = s;
                        STORE.with(|cell| cell.borrow().retry(&retry_src))
                    })
            }
        };
        block = block.child(cell.absolute(x, y));
    }
    Some(block)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodable_accepts_image_mimes_with_params() {
        assert!(decodable("image/png"));
        assert!(decodable("IMAGE/JPEG"));
        assert!(decodable("image/svg+xml; charset=utf-8"));
        assert!(decodable("image/webp"));
    }

    #[test]
    fn decodable_rejects_non_image_and_unsupported() {
        for mime in ["text/html", "application/pdf", "image/heic", "image/avif-sequence", "", "image/pngx"] {
            assert!(!decodable(mime), "should reject {mime}");
        }
    }

    #[test]
    fn mime_for_paths_and_data_urls() {
        assert_eq!(mime_for("/tmp/shot.PNG"), "image/png");
        assert_eq!(mime_for("file:///tmp/photo.jpeg"), "image/jpeg");
        assert_eq!(mime_for("data:image/gif;base64,R0lGOD"), "image/gif");
        assert_eq!(mime_for("https://x.io/pic.webp?size=1"), "image/webp");
        assert_eq!(mime_for("/tmp/notes.txt"), "");
        assert!(decodable_src("/tmp/shot.png"));
        assert!(!decodable_src("/tmp/notes.txt"));
    }

    #[test]
    fn identity_is_stable_and_address_independent() {
        let a = String::from("/tmp/shot.png");
        let b = String::from("/tmp/shot.png");
        assert_eq!(identity(&a), identity(&b));
        assert_eq!(identity("file:///tmp/shot.png"), identity("/tmp/shot.png"));
        assert_ne!(identity("/tmp/shot.png"), identity("/tmp/other.png"));
        assert_eq!(identity(&a).len(), 16);
    }

    #[test]
    fn gallery_id_is_the_place_not_the_bytes() {
        assert_eq!(gallery_id("thread", 2), "thread:2");
        assert_ne!(gallery_id("thread", 2), gallery_id("thread", 3));
    }

    #[test]
    fn fit_keeps_aspect_and_a_minimum_tile() {
        assert_eq!(fit(400.0, 200.0, 320.0, 240.0), (320.0, 160.0));
        assert_eq!(fit(1.0, 1.0, 320.0, 240.0), (24.0, 24.0));
        let (w, h) = fit(1200.0, 600.0, 320.0, 240.0);
        assert!(w <= 320.5 && h <= 240.5 && w > h);
    }

    #[test]
    fn target_px_clamps_and_rounds_up() {
        assert_eq!(target_px(480.0, 2.0), 960);
        assert_eq!(target_px(480.0, 0.0), 1);
        assert_eq!(target_px(f32::NAN, 2.0), 1);
        assert_eq!(target_px(10_000.0, 4.0), 8192);
    }

    #[test]
    fn scaled_weight_budget_shrinks_with_the_thumbnail() {
        let full = scaled_weight(Some([4000, 3000]), 0);
        let thumb = scaled_weight(Some([4000, 3000]), 960);
        assert!(thumb < full / 10, "thumb {thumb} should be far below full {full}");
        assert_eq!(scaled_weight(Some([100, 50]), 50), 50 * 25 * 16 / 3);
        assert!(scaled_weight(None, 480) >= 64 * 1024);
    }

    #[test]
    fn dimensions_read_png_headers_without_decoding() {
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::new(4, 2))
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        assert_eq!(dimensions(&bytes), Some([4, 2]));
        assert_eq!(dimensions(b"not an image"), None);
    }

    #[test]
    fn eviction_respects_budget_and_evicts_oldest_first() {
        #[derive(Clone)]
        struct Entry { weight: usize, last_used: u64 }
        impl Evictable for Entry {
            fn weight(&self) -> usize { self.weight }
            fn last_used(&self) -> u64 { self.last_used }
        }
        let mut map = HashMap::new();
        map.insert("a", Entry { weight: 10, last_used: 1 });
        map.insert("b", Entry { weight: 20, last_used: 2 });
        map.insert("c", Entry { weight: 30, last_used: 3 });
        assert!(evict_lru(&mut map, 60).is_empty());
        let evicted = evict_lru(&mut map, 35);
        assert_eq!(evicted, vec!["a", "b"]);
        assert_eq!(map.len(), 1);
        assert!(map.contains_key("c"));
        assert!(map.values().map(Evictable::weight).sum::<usize>() <= 35);
    }

    #[test]
    fn local_paths_and_names() {
        assert_eq!(local_path("file:///tmp/shot.png"), Some(PathBuf::from("/tmp/shot.png")));
        assert_eq!(local_path("/tmp/shot.png"), Some(PathBuf::from("/tmp/shot.png")));
        assert!(local_path("https://x.io/shot.png").is_none());
        assert!(local_path("relative/shot.png").is_none());
        assert_eq!(name("/tmp/shot.png"), "shot.png");
        assert_eq!(name("https://x.io/big.webp?size=1"), "big.webp");
    }

    #[test]
    fn fetcher_delivers_bytes_and_forgets_failures() {
        use std::time::{Duration, Instant};
        let mut media = Media::default();
        assert_eq!(media.get("pic", None), Fetched::Failed("no image source".into()));
        media.set_fetch(Arc::new(|id: &str| Ok(id.as_bytes().to_vec())));
        assert_eq!(media.get("pic", None), Fetched::Loading);
        let deadline = Instant::now() + Duration::from_secs(3);
        while !media.poll() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(media.get("pic", None), Fetched::Ready(Arc::from(&b"pic"[..])));
        media.state.lock().unwrap().insert("bad".into(), Fetched::Failed("boom".into()));
        media.forget("bad");
        assert!(media.state.lock().unwrap().get("bad").is_none());
    }

    #[test]
    fn bento_places_every_tile_within_the_block() {
        assert_eq!(bento(&[], 360.0), ((0.0, 0.0), Vec::new()));
        let (size, tiles) = bento(&[(160.0, 120.0)], 360.0);
        assert_eq!(size, (160.0, 120.0));
        assert_eq!(tiles, vec![[0.0, 0.0, 160.0, 120.0]]);
        for n in [2, 3, 4, 5, 7] {
            let sizes = vec![(120.0, 90.0); n];
            let ((bw, bh), tiles) = bento(&sizes, 400.0);
            assert_eq!(tiles.len(), n, "one tile per image");
            assert!(bw >= 400.0 && bh > 0.0);
            for [x, y, w, h] in tiles {
                assert!(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0);
                assert!(x + w <= bw + 0.5 && y + h <= bh + 0.5);
            }
        }
    }
}
