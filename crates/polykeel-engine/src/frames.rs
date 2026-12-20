//! Shared offscreen capture. Compress on the existing pool while subsequent
//! views render. Only the owner writes files, so errors cannot race cleanup.
use super::*;
use polykeel_render as r;
use std::collections::VecDeque;
use std::sync::{
    OnceLock,
    mpsc::{self, Receiver},
};

const CACHE_BYTES: usize = 32 * 1024 * 1024;
const MAX_IN_FLIGHT: usize = 48 * 1024 * 1024;
type Bytes = Arc<Vec<u8>>;
type Saved = r::CaptureResult<Bytes>;

#[derive(Default)]
pub(crate) struct Frames<K = r::RenderConfig> {
    bytes: usize,
    entries: VecDeque<(K, Saved)>,
}
impl<K: PartialEq> Frames<K> {
    fn get(&self, key: &K) -> Option<Saved> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    }
    fn insert(&mut self, key: K, capture: Saved) {
        let n = capture.png.len();
        if n > CACHE_BYTES || self.entries.iter().any(|(k, _)| *k == key) {
            return;
        }
        while self.bytes + n > CACHE_BYTES || self.entries.len() >= 32 {
            self.bytes -= self.entries.pop_front().unwrap().1.png.len();
        }
        self.bytes += n;
        self.entries.push_back((key, capture));
    }
}

enum Png {
    Ready(Bytes),
    Encoding(Receiver<Result<Bytes>>),
}
impl Png {
    fn encode(pixels: r::FramePixels, parallel: bool) -> Result<Self> {
        // A library client may run inside a single-thread Rayon pool.
        // Never block a pool worker waiting for work in that same pool.
        if parallel && rayon::current_thread_index().is_none() && rayon::current_num_threads() > 1 {
            let (send, receive) = mpsc::channel();
            rayon::spawn(move || {
                let _ = send.send(pixels.encode().map(Arc::new));
            });
            Ok(Self::Encoding(receive))
        } else {
            Ok(Self::Ready(Arc::new(pixels.encode()?)))
        }
    }
}

/// The image is available after Queue::finish or immediately for serial
/// comparisons. Scene captures collect these in order until publication.
#[derive(Clone, Default)]
pub(crate) struct Image(Arc<OnceLock<Bytes>>);
impl Image {
    pub fn ready(bytes: Vec<u8>) -> Self {
        Self(Arc::new(OnceLock::from(Arc::new(bytes))))
    }
    pub fn bytes(&self) -> Result<&[u8]> {
        self.0
            .get()
            .map(|b| b.as_slice())
            .ok_or_else(|| invalid("capture still pending"))
    }
    fn publish(&self, path: Option<PathBuf>, bytes: Bytes) -> Result<()> {
        if let Some(path) = path {
            fs::write(path, bytes.as_slice()).map_err(invalid)?;
        }
        self.0.set(bytes).map_err(|_| invalid("duplicate capture"))
    }
}

pub(crate) struct Output<'a, K> {
    pub cache: &'a mut Frames<K>,
    pub key: Option<&'a K>,
    pub path: Option<PathBuf>,
    pub parallel: bool,
}
struct Pending<K> {
    receive: Receiver<Result<Bytes>>,
    path: Option<PathBuf>,
    key: Option<K>,
    frame: r::CaptureResult<Image>,
}
#[derive(Default)]
pub(crate) struct Queue<K = r::RenderConfig> {
    bytes: usize,
    pending: VecDeque<Pending<K>>,
}
impl<K: Clone + PartialEq> Queue<K> {
    pub fn capture(
        &mut self,
        renderer: &mut r::HeadlessRenderer,
        scene: &r::RenderScene,
        cfg: &r::RenderConfig,
        target: Output<'_, K>,
    ) -> Result<(r::CaptureResult<Image>, bool)> {
        let Output {
            cache,
            key,
            path,
            parallel,
        } = target;
        if let Some(hit) = key.and_then(|k| cache.get(k)) {
            let (frame, bytes) = hit.split_png();
            let image = Image::default();
            image.publish(path, bytes)?;
            return Ok((frame.map_png(|()| image), true));
        }
        let (w, h) = cfg.preset.dimensions();
        let bytes = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        while !self.pending.is_empty()
            && (self.pending.len() >= 4 || self.bytes.saturating_add(bytes) > MAX_IN_FLIGHT)
        {
            self.flush(cache)?;
        }
        let capture = renderer.capture_with(scene, cfg, |pixels| Png::encode(pixels, parallel))?;
        let (frame, request) = capture.split_png();
        let frame = frame.map_png(|()| Image::default());
        match request {
            Png::Ready(bytes) => {
                frame.png.publish(path, bytes.clone())?;
                if let Some(key) = key {
                    cache.insert(key.clone(), frame.clone().map_png(|_| bytes));
                }
            }
            Png::Encoding(receive) => {
                self.bytes += bytes;
                self.pending.push_back(Pending {
                    path,
                    receive,
                    key: key.cloned(),
                    frame: frame.clone(),
                });
            }
        }
        Ok((frame, false))
    }
    fn flush(&mut self, cache: &mut Frames<K>) -> Result<()> {
        let Some(p) = self.pending.pop_front() else {
            return Ok(());
        };
        self.bytes -= p.frame.width as usize * p.frame.height as usize * 4;
        let bytes = p.receive.recv().map_err(invalid)??;
        p.frame.png.publish(p.path, bytes.clone())?;
        if let Some(key) = p.key {
            cache.insert(key, p.frame.map_png(|_| bytes));
        }
        Ok(())
    }
    pub fn finish(&mut self, cache: &mut Frames<K>) -> Result<()> {
        while !self.pending.is_empty() {
            self.flush(cache)?;
        }
        Ok(())
    }
}
