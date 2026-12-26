#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub w: u32,
    pub h: u32,
}

/// A decoded (not yet cropped) image frame in RGBA8.
#[derive(Clone, Debug, PartialEq)]
pub struct RawFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
    /// Frame duration in ms, `0` for still images.
    pub duration: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    Static,
    Animated,
}

/// One discovered source file; `Animated` sources hold one logical animation.
#[derive(Clone, Debug, PartialEq)]
pub struct RawSource {
    /// Path relative to the input root with `/` separators.
    pub rel: String,
    /// The root the file was found under: `0` is the input folder, `n` the `(n - 1)`-th entry of `inputs`.
    pub input: usize,
    pub kind: SourceKind,
    pub frames: Vec<RawFrame>,
}

/// Frame geometry and content after cropping transparent edges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrimmedFrame {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Offset of the cropped content inside the original frame.
    pub offset_x: u32,
    pub offset_y: u32,
    pub source_width: u32,
    pub source_height: u32,
    pub trimmed: bool,
}

/// A frame ready for packing, with its final manifest name.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub trimmed: TrimmedFrame,
    /// Manifest key, e.g. `ui/button` or `hero/run_000`.
    pub name: String,
    /// Index inside the animation, `0` for a standalone sprite.
    pub index: usize,
    /// Animation name for animation frames.
    pub animation: Option<String>,
    /// Duration in ms, `0` for still images.
    pub duration: f64,
    /// Source path relative to the input root; a sequence gives the path its frames share, without the index.
    pub source: String,
    /// The input the source belongs to, as in [`RawSource::input`].
    pub input: usize,
}

/// A frame placed on an atlas page; `rect` is the sprite rect without extrude.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedFrame<'a> {
    pub frame: &'a Frame,
    pub page: usize,
    pub rect: Rect,
    pub rotated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtlasPageInfo {
    pub index: usize,
    /// File name of the page image, e.g. `atlas.png`.
    pub file: String,
    pub width: u32,
    pub height: u32,
}

/// Format-neutral description of a packed frame, consumed by the manifest writers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtlasFrameEntry {
    pub name: String,
    pub page: usize,
    /// Region inside the atlas page; `w`/`h` are the unrotated sprite size.
    pub frame: Rect,
    pub rotated: bool,
    pub trimmed: bool,
    /// Size of the original (untrimmed) frame.
    pub source_size: Size,
    /// Offset of the trimmed content inside the original frame.
    pub source_offset_x: u32,
    pub source_offset_y: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AtlasAnimationInfo {
    pub name: String,
    pub frames: Vec<String>,
    /// Total duration in ms.
    pub duration: f64,
    pub fps: f64,
}

/// Everything a manifest writer needs, independent of the output format.
#[derive(Clone, Debug, PartialEq)]
pub struct AtlasResult {
    pub pages: Vec<AtlasPageInfo>,
    pub frames: Vec<AtlasFrameEntry>,
    pub animations: Vec<AtlasAnimationInfo>,
    pub scale: u8,
    pub hash: String,
    /// File names produced by the whole run (pages + manifests).
    pub generated: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Contents {
    Bytes(Vec<u8>),
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestFile {
    /// File name relative to the output directory.
    pub file: String,
    pub contents: Contents,
}

impl Contents {
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Contents::Bytes(bytes) => bytes,
            Contents::Text(text) => text.as_bytes(),
        }
    }
}
