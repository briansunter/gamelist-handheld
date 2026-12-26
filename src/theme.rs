use crate::model::PadTone;

pub const SCREEN_W: u32 = 640;
pub const SCREEN_H: u32 = 480;
pub const TOP_BAR_H: f32 = 42.0;
pub const BOTTOM_BAR_H: f32 = 34.0;
pub const CONTENT_Y: f32 = TOP_BAR_H;
pub const CONTENT_H: f32 = SCREEN_H as f32 - TOP_BAR_H - BOTTOM_BAR_H;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    #[allow(clippy::self_named_constructors)]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    pub fn to_skia(self) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba8(self.r, self.g, self.b, self.a)
    }
}

// Game List dark palette (from game-lists src/styles/base.css)
pub const BG: Rgba = Rgba::rgb(11, 11, 16);
pub const BG_RAISED: Rgba = Rgba::rgb(17, 17, 25);
pub const SURFACE: Rgba = Rgba::rgb(22, 22, 32);
pub const SURFACE_2: Rgba = Rgba::rgb(31, 31, 44);
pub const SURFACE_3: Rgba = Rgba::rgb(44, 44, 62);
pub const LINE: Rgba = Rgba::rgb(39, 39, 54);
pub const LINE_2: Rgba = Rgba::rgb(62, 62, 84);

pub const TEXT: Rgba = Rgba::rgb(248, 248, 252);
pub const TEXT_2: Rgba = Rgba::rgb(218, 217, 232);
pub const MUTED: Rgba = Rgba::rgb(174, 172, 198);
pub const FAINT: Rgba = Rgba::rgb(138, 136, 162);

pub const ACCENT: Rgba = Rgba::rgb(122, 89, 245);
pub const ACCENT_2: Rgba = Rgba::rgb(185, 166, 255);
pub const FOCUS: Rgba = Rgba::rgb(168, 144, 255);
pub const ON_FILL: Rgba = Rgba::rgb(18, 15, 12);

// The Pad — Game List's six iconic built-in colors
pub const BOOKMARKED: Rgba = Rgba::rgb(255, 134, 188);
pub const QUEUED: Rgba = Rgba::rgb(255, 197, 61);
pub const PLAYING: Rgba = Rgba::rgb(70, 219, 230);
pub const OWNED: Rgba = Rgba::rgb(92, 176, 255);
pub const PLAYED: Rgba = Rgba::rgb(183, 155, 255);
pub const FINISHED: Rgba = Rgba::rgb(61, 220, 151);

pub const HIGH: Rgba = Rgba::rgb(61, 220, 151);
pub const MID: Rgba = Rgba::rgb(255, 197, 61);
pub const LOW: Rgba = Rgba::rgb(255, 123, 105);
pub const DANGER: Rgba = Rgba::rgb(218, 68, 56);

pub fn pad_color(tone: PadTone) -> Rgba {
    match tone {
        PadTone::Bookmarked => BOOKMARKED,
        PadTone::Queued => QUEUED,
        PadTone::Playing => PLAYING,
        PadTone::Owned => OWNED,
        PadTone::Played => PLAYED,
        PadTone::Finished => FINISHED,
    }
}

pub fn rating_color(score_out_of_10: i32) -> Rgba {
    if score_out_of_10 >= 8 {
        HIGH
    } else if score_out_of_10 >= 5 {
        MID
    } else {
        LOW
    }
}

pub fn critic_color(score_out_of_100: i32) -> Rgba {
    if score_out_of_100 >= 80 {
        HIGH
    } else if score_out_of_100 >= 60 {
        MID
    } else {
        LOW
    }
}

pub fn custom_list_color(name: &str) -> Rgba {
    const PALETTE: [Rgba; 6] = [
        Rgba::rgb(255, 111, 174), // rose pink
        Rgba::rgb(66, 214, 212),  // aqua teal
        Rgba::rgb(255, 154, 82),  // warm tangerine
        Rgba::rgb(144, 224, 92),  // lime
        Rgba::rgb(255, 118, 118), // coral
        Rgba::rgb(138, 174, 255), // periwinkle
    ];
    let mut hash: usize = 5381;
    for b in name.bytes() {
        hash = hash.wrapping_mul(33).wrapping_add(b as usize);
    }
    PALETTE[hash % PALETTE.len()]
}
