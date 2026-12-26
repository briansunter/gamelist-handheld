use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, RgbaImage};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tiny_skia::{
    Color, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Rect, SpreadMode,
    Transform,
};

pub const CARD_W: u32 = 132;
pub const CARD_H: u32 = 176;
pub const DETAIL_W: u32 = 152;
pub const DETAIL_H: u32 = 202;
pub const MINI_W: u32 = 38;
pub const MINI_H: u32 = 50;
pub const BACKDROP_W: u32 = 160;
pub const BACKDROP_H: u32 = 120;

const MAX_IN_MEMORY_COVERS: usize = 96;
const MAX_IN_MEMORY_MEDIA: usize = 24;
pub const MEDIA_THUMB_W: u32 = 136;
pub const MEDIA_THUMB_H: u32 = 76;
pub const MEDIA_FULL_MAX_W: u32 = 604;
pub const MEDIA_FULL_MAX_H: u32 = 356;

#[derive(Clone)]
pub struct CoverBundle {
    pub card: Arc<Pixmap>,
    pub detail: Arc<Pixmap>,
    pub mini: Arc<Pixmap>,
    pub backdrop: Arc<Pixmap>,
    #[allow(dead_code)]
    pub accent: [u8; 3],
}

#[derive(Clone)]
pub struct MediaBundle {
    pub thumb: Arc<Pixmap>,
    pub full: Arc<Pixmap>,
}

enum FetchJob {
    Cover(String),
    Media(String),
}

enum FetchResult {
    Cover {
        url: String,
        bundle: Option<CoverBundle>,
    },
    Media {
        url: String,
        bundle: Option<MediaBundle>,
    },
}

pub struct ImageCache {
    cache_dir: PathBuf,
    media_dir: PathBuf,
    loaded: HashMap<String, CoverBundle>,
    lru: VecDeque<String>,
    media_loaded: HashMap<String, MediaBundle>,
    media_lru: VecDeque<String>,
    pending: HashSet<String>,
    failed: HashSet<String>,
    job_tx: Sender<FetchJob>,
    res_rx: Receiver<FetchResult>,
}

impl ImageCache {
    pub fn new(cache_dir: PathBuf) -> Self {
        let covers_dir = cache_dir.join("covers");
        let media_dir = cache_dir.join("media");
        let _ = fs::create_dir_all(&covers_dir);
        let _ = fs::create_dir_all(&media_dir);

        let (job_tx, job_rx) = mpsc::channel::<FetchJob>();
        let (res_tx, res_rx) = mpsc::channel::<FetchResult>();
        let shared_rx = Arc::new(Mutex::new(job_rx));

        // 4 worker threads so cover grids & screenshots populate swiftly on Wi-Fi without blocking UI
        for _ in 0..4 {
            let rx = Arc::clone(&shared_rx);
            let tx = res_tx.clone();
            let cdir = covers_dir.clone();
            let mdir = media_dir.clone();
            thread::spawn(move || {
                let agent = ureq::AgentBuilder::new()
                    .timeout_connect(Duration::from_secs(6))
                    .timeout_read(Duration::from_secs(12))
                    .user_agent("GameList-ROCKNIX/0.2")
                    .build();

                loop {
                    let job = {
                        let guard = match rx.lock() {
                            Ok(g) => g,
                            Err(_) => break,
                        };
                        match guard.recv() {
                            Ok(j) => j,
                            Err(_) => break,
                        }
                    };
                    match job {
                        FetchJob::Cover(url) => {
                            let bundle = load_or_fetch_cover(&agent, &cdir, &url);
                            let _ = tx.send(FetchResult::Cover { url, bundle });
                        }
                        FetchJob::Media(url) => {
                            let bundle = load_or_fetch_media(&agent, &mdir, &url);
                            let _ = tx.send(FetchResult::Media { url, bundle });
                        }
                    }
                }
            });
        }

        Self {
            cache_dir: covers_dir,
            media_dir,
            loaded: HashMap::new(),
            lru: VecDeque::new(),
            media_loaded: HashMap::new(),
            media_lru: VecDeque::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            job_tx,
            res_rx,
        }
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(res) = self.res_rx.try_recv() {
            match res {
                FetchResult::Cover { url, bundle } => {
                    self.pending.remove(&url);
                    if let Some(b) = bundle {
                        self.insert(url, b);
                        changed = true;
                    } else {
                        self.failed.insert(url);
                    }
                }
                FetchResult::Media { url, bundle } => {
                    self.pending.remove(&url);
                    if let Some(b) = bundle {
                        self.insert_media(url, b);
                        changed = true;
                    } else {
                        self.failed.insert(url);
                    }
                }
            }
        }
        changed
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    fn insert(&mut self, url: String, bundle: CoverBundle) {
        if !self.loaded.contains_key(&url) {
            self.lru.push_back(url.clone());
        }
        self.loaded.insert(url, bundle);
        while self.loaded.len() > MAX_IN_MEMORY_COVERS {
            if let Some(oldest) = self.lru.pop_front() {
                self.loaded.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn insert_media(&mut self, url: String, bundle: MediaBundle) {
        if !self.media_loaded.contains_key(&url) {
            self.media_lru.push_back(url.clone());
        }
        self.media_loaded.insert(url, bundle);
        while self.media_loaded.len() > MAX_IN_MEMORY_MEDIA {
            if let Some(oldest) = self.media_lru.pop_front() {
                self.media_loaded.remove(&oldest);
            } else {
                break;
            }
        }
    }

    pub fn get(&mut self, url: &str) -> Option<&CoverBundle> {
        if self.loaded.contains_key(url) {
            return self.loaded.get(url);
        }
        if url.starts_with("demo://") {
            let bundle = generate_demo_cover(url);
            self.insert(url.to_string(), bundle);
            return self.loaded.get(url);
        }
        if !self.pending.contains(url) && !self.failed.contains(url) {
            self.pending.insert(url.to_string());
            let _ = self.job_tx.send(FetchJob::Cover(url.to_string()));
        }
        None
    }

    pub fn get_media(&mut self, url: &str) -> Option<&MediaBundle> {
        if self.media_loaded.contains_key(url) {
            return self.media_loaded.get(url);
        }
        if url.starts_with("demo-shot://") {
            let bundle = generate_demo_media(url);
            self.insert_media(url.to_string(), bundle);
            return self.media_loaded.get(url);
        }
        if !self.pending.contains(url) && !self.failed.contains(url) {
            self.pending.insert(url.to_string());
            let _ = self.job_tx.send(FetchJob::Media(url.to_string()));
        }
        None
    }

    pub fn clear_disk_cache(&mut self) -> usize {
        self.loaded.clear();
        self.lru.clear();
        self.media_loaded.clear();
        self.media_lru.clear();
        self.failed.clear();
        let mut removed = 0;
        for dir in [&self.cache_dir, &self.media_dir] {
            if let Ok(entries) = fs::read_dir(dir) {
                for e in entries.flatten() {
                    if fs::remove_file(e.path()).is_ok() {
                        removed += 1;
                    }
                }
            }
        }
        removed
    }

    pub fn disk_cache_stats(&self) -> (usize, u64) {
        let mut count = 0usize;
        let mut bytes = 0u64;
        for dir in [&self.cache_dir, &self.media_dir] {
            if let Ok(entries) = fs::read_dir(dir) {
                for e in entries.flatten() {
                    if let Ok(meta) = e.metadata() {
                        if meta.is_file() {
                            count += 1;
                            bytes += meta.len();
                        }
                    }
                }
            }
        }
        (count, bytes)
    }
}

fn cache_filename(url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(url.as_bytes());
    format!("{}.img", hex::encode(hasher.finalize()))
}

fn load_or_fetch_cover(agent: &ureq::Agent, dir: &Path, url: &str) -> Option<CoverBundle> {
    if url.starts_with("demo://") {
        return Some(generate_demo_cover(url));
    }

    let raw_bytes = fetch_cached_bytes(agent, dir, url)?;
    let img = image::load_from_memory(&raw_bytes).ok()?;
    Some(build_bundle_from_image(&img))
}

fn load_or_fetch_media(agent: &ureq::Agent, dir: &Path, url: &str) -> Option<MediaBundle> {
    if url.starts_with("demo-shot://") {
        return Some(generate_demo_media(url));
    }

    let raw_bytes = fetch_cached_bytes(agent, dir, url)?;
    let img = image::load_from_memory(&raw_bytes).ok()?;
    Some(build_media_from_image(&img))
}

fn fetch_cached_bytes(agent: &ureq::Agent, dir: &Path, url: &str) -> Option<Vec<u8>> {
    let path = dir.join(cache_filename(url));
    if let Ok(bytes) = fs::read(&path) {
        return Some(bytes);
    }
    let resp = agent.get(url).call().ok()?;
    let mut buf = Vec::new();
    let mut reader = resp.into_reader();
    std::io::Read::read_to_end(&mut reader, &mut buf).ok()?;
    if buf.len() > 8 * 1024 * 1024 {
        return None;
    }
    let _ = fs::write(&path, &buf);
    Some(buf)
}

fn build_media_from_image(img: &DynamicImage) -> MediaBundle {
    let thumb_rgba = resize_cover_crop(img, MEDIA_THUMB_W, MEDIA_THUMB_H);
    let full_rgba = img
        .resize(MEDIA_FULL_MAX_W, MEDIA_FULL_MAX_H, FilterType::Triangle)
        .to_rgba8();
    MediaBundle {
        thumb: Arc::new(rgba_to_pixmap(&thumb_rgba)),
        full: Arc::new(rgba_to_pixmap(&full_rgba)),
    }
}

fn generate_demo_media(url: &str) -> MediaBundle {
    let slug = url.strip_prefix("demo-shot://").unwrap_or("1");
    let (c1, c2, c3) = match slug {
        "1" => ([22, 34, 88], [218, 118, 44], [255, 224, 102]),
        "2" => ([16, 62, 54], [48, 168, 128], [218, 255, 168]),
        _ => ([44, 22, 74], [156, 64, 148], [134, 224, 255]),
    };
    let mut pm = Pixmap::new(MEDIA_FULL_MAX_W, MEDIA_FULL_MAX_H).unwrap();
    let w = MEDIA_FULL_MAX_W as f32;
    let h = MEDIA_FULL_MAX_H as f32;
    let paint = Paint {
        shader: LinearGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(w, h),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(c1[0], c1[1], c1[2], 255)),
                GradientStop::new(0.7, Color::from_rgba8(c2[0], c2[1], c2[2], 255)),
                GradientStop::new(1.0, Color::from_rgba8(14, 14, 22, 255)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap(),
        ..Paint::default()
    };
    pm.fill_rect(
        Rect::from_xywh(0.0, 0.0, w, h).unwrap(),
        &paint,
        Transform::identity(),
        None,
    );
    let mut acc = Paint::default();
    acc.set_color_rgba8(c3[0], c3[1], c3[2], 180);
    acc.anti_alias = true;
    if let Some(c) = PathBuilder::from_circle(w * 0.5, h * 0.45, 58.0) {
        pm.fill_path(
            &c,
            &acc,
            tiny_skia::FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let mut rgba = RgbaImage::new(MEDIA_FULL_MAX_W, MEDIA_FULL_MAX_H);
    let src = pm.data();
    for (i, px) in rgba.pixels_mut().enumerate() {
        px[0] = src[i * 4];
        px[1] = src[i * 4 + 1];
        px[2] = src[i * 4 + 2];
        px[3] = 255;
    }
    build_media_from_image(&DynamicImage::ImageRgba8(rgba))
}

fn build_bundle_from_image(img: &DynamicImage) -> CoverBundle {
    let card_rgba = resize_cover_crop(img, CARD_W, CARD_H);
    let detail_rgba = resize_cover_crop(img, DETAIL_W, DETAIL_H);
    let mini_rgba = resize_cover_crop(img, MINI_W, MINI_H);

    // Build atmospheric blurred darkened backdrop
    let tiny = img.resize_to_fill(40, 30, FilterType::Triangle).to_rgba8();
    let blurred = DynamicImage::ImageRgba8(tiny)
        .blur(2.5)
        .resize_exact(BACKDROP_W, BACKDROP_H, FilterType::Triangle)
        .to_rgba8();
    let accent = extract_accent(&card_rgba);

    let mut backdrop_rgba = blurred;
    for p in backdrop_rgba.pixels_mut() {
        p[0] = ((p[0] as u32 * 45) / 100) as u8;
        p[1] = ((p[1] as u32 * 45) / 100) as u8;
        p[2] = ((p[2] as u32 * 52) / 100) as u8;
        p[3] = 255;
    }

    CoverBundle {
        card: Arc::new(rgba_to_pixmap(&card_rgba)),
        detail: Arc::new(rgba_to_pixmap(&detail_rgba)),
        mini: Arc::new(rgba_to_pixmap(&mini_rgba)),
        backdrop: Arc::new(rgba_to_pixmap(&backdrop_rgba)),
        accent,
    }
}

fn resize_cover_crop(img: &DynamicImage, target_w: u32, target_h: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return RgbaImage::new(target_w, target_h);
    }
    img.resize_to_fill(target_w, target_h, FilterType::Triangle)
        .to_rgba8()
}

fn rgba_to_pixmap(img: &RgbaImage) -> Pixmap {
    let mut pm = Pixmap::new(img.width(), img.height()).expect("valid pixmap dims");
    let dst = pm.data_mut();
    for (i, p) in img.pixels().enumerate() {
        let a = p[3] as u32;
        // tiny-skia uses premultiplied RGBA
        dst[i * 4] = ((p[0] as u32 * a + 127) / 255) as u8;
        dst[i * 4 + 1] = ((p[1] as u32 * a + 127) / 255) as u8;
        dst[i * 4 + 2] = ((p[2] as u32 * a + 127) / 255) as u8;
        dst[i * 4 + 3] = p[3];
    }
    pm
}

fn extract_accent(img: &RgbaImage) -> [u8; 3] {
    let mut r_sum = 0u64;
    let mut g_sum = 0u64;
    let mut b_sum = 0u64;
    let mut count = 0u64;
    for y in (0..img.height()).step_by(6) {
        for x in (0..img.width()).step_by(6) {
            let p = img.get_pixel(x, y);
            let max_c = p[0].max(p[1]).max(p[2]);
            let min_c = p[0].min(p[1]).min(p[2]);
            // Prefer saturated mid-bright pixels
            if max_c > 60 && (max_c - min_c) > 25 {
                r_sum += p[0] as u64;
                g_sum += p[1] as u64;
                b_sum += p[2] as u64;
                count += 1;
            }
        }
    }
    if count == 0 {
        return [124, 92, 255];
    }
    [
        (r_sum / count) as u8,
        (g_sum / count) as u8,
        (b_sum / count) as u8,
    ]
}

/// Generates stylized, vibrant retro box-art illustrations for built-in demo games!
fn generate_demo_cover(url: &str) -> CoverBundle {
    let slug = url.strip_prefix("demo://").unwrap_or("default");
    let (c1, c2, c3, motif) = match slug {
        "chrono" => ([28, 42, 112], [235, 130, 48], [255, 224, 102], 0),
        "metroid" => ([24, 18, 56], [198, 44, 72], [72, 232, 178], 1),
        "minish" => ([22, 92, 54], [64, 178, 92], [255, 212, 74], 2),
        "aria" => ([22, 16, 44], [116, 44, 148], [218, 228, 255], 3),
        "fusion" => ([16, 36, 78], [40, 142, 212], [255, 198, 62], 1),
        "earthbound" => ([152, 28, 42], [224, 94, 52], [255, 224, 96], 0),
        "advwars" => ([28, 86, 152], [226, 74, 58], [255, 214, 78], 4),
        "ff6" => ([38, 24, 62], [118, 64, 146], [236, 196, 128], 3),
        "emerald" => ([14, 72, 58], [32, 168, 112], [198, 255, 146], 2),
        "goldensun" => ([88, 38, 18], [222, 136, 36], [255, 234, 124], 0),
        "celeste" => ([34, 24, 76], [214, 72, 132], [116, 214, 255], 4),
        "hollow" => ([18, 24, 38], [56, 78, 116], [210, 228, 248], 3),
        _ => ([48, 36, 98], [115, 81, 238], [255, 197, 61], 0),
    };

    let mut pm = Pixmap::new(DETAIL_W, DETAIL_H).unwrap();
    let w = DETAIL_W as f32;
    let h = DETAIL_H as f32;

    // Rich diagonal gradient backdrop
    let paint = Paint {
        shader: LinearGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(w, h),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(c1[0], c1[1], c1[2], 255)),
                GradientStop::new(0.65, Color::from_rgba8(c2[0], c2[1], c2[2], 255)),
                GradientStop::new(1.0, Color::from_rgba8(c1[0] / 2, c1[1] / 2, c1[2] / 2, 255)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap(),
        ..Paint::default()
    };
    pm.fill_rect(
        Rect::from_xywh(0.0, 0.0, w, h).unwrap(),
        &paint,
        Transform::identity(),
        None,
    );

    // Subtle geometric retro cover emblem
    let mut glow = Paint::default();
    glow.set_color_rgba8(c3[0], c3[1], c3[2], 55);
    glow.anti_alias = true;
    if let Some(circle) = PathBuilder::from_circle(w * 0.5, h * 0.42, 46.0) {
        pm.fill_path(
            &circle,
            &glow,
            tiny_skia::FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    let mut accent_p = Paint::default();
    accent_p.set_color_rgba8(c3[0], c3[1], c3[2], 215);
    accent_p.anti_alias = true;

    match motif {
        0 => {
            // Radiant pendulum / clockwork ring
            if let Some(c) = PathBuilder::from_circle(w * 0.5, h * 0.42, 26.0) {
                pm.fill_path(
                    &c,
                    &accent_p,
                    tiny_skia::FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            let mut inner = Paint::default();
            inner.set_color_rgba8(c1[0], c1[1], c1[2], 235);
            inner.anti_alias = true;
            if let Some(c) = PathBuilder::from_circle(w * 0.5, h * 0.42, 16.0) {
                pm.fill_path(
                    &c,
                    &inner,
                    tiny_skia::FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        1 => {
            // Sci-fi visor chevron
            let mut pb = PathBuilder::new();
            pb.move_to(w * 0.22, h * 0.34);
            pb.line_to(w * 0.78, h * 0.34);
            pb.line_to(w * 0.66, h * 0.52);
            pb.line_to(w * 0.50, h * 0.46);
            pb.line_to(w * 0.34, h * 0.52);
            pb.close();
            if let Some(path) = pb.finish() {
                pm.fill_path(
                    &path,
                    &accent_p,
                    tiny_skia::FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        2 => {
            // Triforce / emerald crest triangles
            let mut pb = PathBuilder::new();
            pb.move_to(w * 0.50, h * 0.24);
            pb.line_to(w * 0.74, h * 0.54);
            pb.line_to(w * 0.26, h * 0.54);
            pb.close();
            if let Some(path) = pb.finish() {
                pm.fill_path(
                    &path,
                    &accent_p,
                    tiny_skia::FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        3 => {
            // Gothic moon & spire
            if let Some(c) = PathBuilder::from_circle(w * 0.54, h * 0.36, 28.0) {
                pm.fill_path(
                    &c,
                    &accent_p,
                    tiny_skia::FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            let mut dark = Paint::default();
            dark.set_color_rgba8(c1[0], c1[1], c1[2], 245);
            dark.anti_alias = true;
            if let Some(c) = PathBuilder::from_circle(w * 0.63, h * 0.33, 24.0) {
                pm.fill_path(
                    &c,
                    &dark,
                    tiny_skia::FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        _ => {
            // Pixel mountain / chevron peaks
            let mut pb = PathBuilder::new();
            pb.move_to(w * 0.14, h * 0.60);
            pb.line_to(w * 0.44, h * 0.26);
            pb.line_to(w * 0.62, h * 0.46);
            pb.line_to(w * 0.74, h * 0.34);
            pb.line_to(w * 0.88, h * 0.60);
            pb.close();
            if let Some(path) = pb.finish() {
                pm.fill_path(
                    &path,
                    &accent_p,
                    tiny_skia::FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }

    // Bottom vignette & retro cartridge border stripe
    let vig = Paint {
        shader: LinearGradient::new(
            Point::from_xy(0.0, h * 0.55),
            Point::from_xy(0.0, h),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(10, 10, 16, 0)),
                GradientStop::new(1.0, Color::from_rgba8(10, 10, 16, 210)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .unwrap(),
        ..Paint::default()
    };
    pm.fill_rect(
        Rect::from_xywh(0.0, h * 0.55, w, h * 0.45).unwrap(),
        &vig,
        Transform::identity(),
        None,
    );

    // Subtle top glossy highlight stripe
    let mut sheen = Paint::default();
    sheen.set_color_rgba8(255, 255, 255, 28);
    pm.fill_rect(
        Rect::from_xywh(0.0, 0.0, w, 3.0).unwrap(),
        &sheen,
        Transform::identity(),
        None,
    );

    // Convert pixmap to DynamicImage so card/mini/backdrop stay consistent
    let mut rgba = RgbaImage::new(DETAIL_W, DETAIL_H);
    let src = pm.data();
    for (i, px) in rgba.pixels_mut().enumerate() {
        px[0] = src[i * 4];
        px[1] = src[i * 4 + 1];
        px[2] = src[i * 4 + 2];
        px[3] = 255;
    }
    let dyn_img = DynamicImage::ImageRgba8(rgba);
    build_bundle_from_image(&dyn_img)
}
