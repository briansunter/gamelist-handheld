use crate::gfx::{Canvas, FontKind};
use crate::theme::{self, Rgba, SCREEN_H, SCREEN_W};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OskLayer {
    Lower,
    Upper,
    Symbols,
}

impl OskLayer {
    pub fn next(self) -> Self {
        match self {
            OskLayer::Lower => OskLayer::Upper,
            OskLayer::Upper => OskLayer::Symbols,
            OskLayer::Symbols => OskLayer::Lower,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            OskLayer::Lower => "abc",
            OskLayer::Upper => "ABC",
            OskLayer::Symbols => "123/#",
        }
    }

    fn rows(self) -> [&'static [&'static str]; 4] {
        match self {
            OskLayer::Lower => [
                &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
                &["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"],
                &["a", "s", "d", "f", "g", "h", "j", "k", "l", "-"],
                &["z", "x", "c", "v", "b", "n", "m", ".", "_", "/"],
            ],
            OskLayer::Upper => [
                &["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
                &["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"],
                &["A", "S", "D", "F", "G", "H", "J", "K", "L", ":"],
                &["Z", "X", "C", "V", "B", "N", "M", "!", "?", "'"],
            ],
            OskLayer::Symbols => [
                &["!", "@", "#", "$", "%", "^", "&", "*", "(", ")"],
                &["-", "_", "=", "+", "[", "]", "{", "}", "|", "\\"],
                &[":", ";", "\"", "'", "<", ">", ",", ".", "?", "/"],
                &[
                    "~", "`", "https://", ".dev", ".com", "glk_", " ", "CLR", "DEL", "OK",
                ],
            ],
        }
    }
}

#[derive(Debug, Clone)]
pub enum OskAction {
    None,
    #[allow(dead_code)]
    Cancel,
    Submit(String),
}

#[derive(Debug, Clone)]
pub struct OnScreenKeyboard {
    pub title: String,
    pub hint: String,
    pub value: String,
    pub max_len: usize,
    pub layer: OskLayer,
    pub row: usize, // 0..4 (row 4 = bottom action bar: Shift, Space, Backspace, Clear, Done)
    pub col: usize,
}

impl OnScreenKeyboard {
    pub fn new(
        title: impl Into<String>,
        hint: impl Into<String>,
        initial: impl Into<String>,
        max_len: usize,
    ) -> Self {
        Self {
            title: title.into(),
            hint: hint.into(),
            value: initial.into(),
            max_len,
            layer: OskLayer::Lower,
            row: 1,
            col: 0,
        }
    }

    pub fn move_up(&mut self) {
        if self.row == 0 {
            self.row = 4;
            self.col = self.col.min(4);
        } else {
            self.row -= 1;
            let cols = self.cols_in_row(self.row);
            self.col = self.col.min(cols - 1);
        }
    }

    pub fn move_down(&mut self) {
        if self.row == 4 {
            self.row = 0;
        } else {
            self.row += 1;
        }
        let cols = self.cols_in_row(self.row);
        self.col = self.col.min(cols - 1);
    }

    pub fn move_left(&mut self) {
        let cols = self.cols_in_row(self.row);
        self.col = (self.col + cols - 1) % cols;
    }

    pub fn move_right(&mut self) {
        let cols = self.cols_in_row(self.row);
        self.col = (self.col + 1) % cols;
    }

    fn cols_in_row(&self, row: usize) -> usize {
        if row == 4 {
            5
        } else {
            10
        }
    }

    pub fn push_str(&mut self, s: &str) {
        for ch in s.chars() {
            if self.value.chars().count() < self.max_len {
                self.value.push(ch);
            }
        }
    }

    pub fn backspace(&mut self) {
        self.value.pop();
    }

    pub fn space(&mut self) {
        self.push_str(" ");
    }

    pub fn cycle_layer(&mut self) {
        self.layer = self.layer.next();
    }

    pub fn press_confirm(&mut self) -> OskAction {
        if self.row == 4 {
            match self.col {
                0 => {
                    self.cycle_layer();
                    OskAction::None
                }
                1 => {
                    self.space();
                    OskAction::None
                }
                2 => {
                    self.backspace();
                    OskAction::None
                }
                3 => {
                    self.value.clear();
                    OskAction::None
                }
                _ => OskAction::Submit(self.value.clone()),
            }
        } else {
            let key = self.layer.rows()[self.row][self.col];
            match key {
                "CLR" => {
                    self.value.clear();
                    OskAction::None
                }
                "DEL" => {
                    self.backspace();
                    OskAction::None
                }
                "OK" => OskAction::Submit(self.value.clone()),
                text => {
                    self.push_str(text);
                    OskAction::None
                }
            }
        }
    }

    pub fn render(&self, canvas: &mut Canvas, tick: u64) {
        // Dim backdrop
        canvas.fill_rect(
            0.0,
            0.0,
            SCREEN_W as f32,
            SCREEN_H as f32,
            Rgba::rgba(5, 5, 10, 205),
        );

        let mx = 26.0;
        let my = 46.0;
        let mw = SCREEN_W as f32 - mx * 2.0;
        let mh = 382.0;

        canvas.fill_round_rect(mx, my, mw, mh, 16.0, theme::BG_RAISED);
        canvas.stroke_round_rect(mx, my, mw, mh, 16.0, 1.5, theme::LINE_2);

        // Header
        canvas.draw_text(
            FontKind::Display,
            17.0,
            mx + 18.0,
            my + 14.0,
            &self.title,
            theme::TEXT,
        );
        canvas.draw_pill(
            mx + mw - 78.0,
            my + 13.0,
            self.layer.label(),
            theme::SURFACE_2,
            theme::ACCENT_2,
            11.0,
        );

        // Text input box
        let ix = mx + 18.0;
        let iy = my + 46.0;
        let iw = mw - 36.0;
        let ih = 40.0;
        canvas.fill_round_rect(ix, iy, iw, ih, 10.0, theme::BG);
        canvas.stroke_round_rect(ix, iy, iw, ih, 10.0, 1.5, theme::ACCENT);

        let blink = (tick / 24).is_multiple_of(2);
        let shown = if self.value.is_empty() {
            if blink {
                format!("|  {}", self.hint)
            } else {
                format!("   {}", self.hint)
            }
        } else {
            let tail: String = if self.value.chars().count() > 44 {
                let skip = self.value.chars().count() - 44;
                format!("...{}", self.value.chars().skip(skip).collect::<String>())
            } else {
                self.value.clone()
            };
            if blink {
                format!("{tail}|")
            } else {
                tail
            }
        };
        let txt_color = if self.value.is_empty() {
            theme::MUTED
        } else {
            theme::TEXT
        };
        canvas.draw_text_ellipsis(
            FontKind::Mono,
            14.0,
            ix + 12.0,
            iy + 11.0,
            iw - 24.0,
            &shown,
            txt_color,
        );

        // 4 rows of 10 keys
        let gx = mx + 18.0;
        let gy = iy + 52.0;
        let gap = 5.0;
        let key_w = (iw - gap * 9.0) / 10.0;
        let key_h = 44.0;
        let rows = self.layer.rows();

        for (r_idx, row_keys) in rows.iter().enumerate() {
            for (c_idx, label) in row_keys.iter().enumerate() {
                let kx = gx + c_idx as f32 * (key_w + gap);
                let ky = gy + r_idx as f32 * (key_h + gap);
                let focused = self.row == r_idx && self.col == c_idx;
                let bg = if focused {
                    theme::ACCENT
                } else {
                    theme::SURFACE
                };
                let fg = if focused {
                    Rgba::rgb(255, 255, 255)
                } else {
                    theme::TEXT
                };
                canvas.fill_round_rect(kx, ky, key_w, key_h, 8.0, bg);
                canvas.stroke_round_rect(
                    kx,
                    ky,
                    key_w,
                    key_h,
                    8.0,
                    if focused { 2.0 } else { 1.0 },
                    if focused {
                        theme::ACCENT_2
                    } else {
                        theme::LINE
                    },
                );
                let font_size = if label.len() > 3 { 10.0 } else { 15.0 };
                canvas.draw_text_centered(
                    if label.len() > 2 {
                        FontKind::Mono
                    } else {
                        FontKind::SemiBold
                    },
                    font_size,
                    kx + key_w * 0.5,
                    ky + (key_h - font_size) * 0.44,
                    if *label == " " { "SPC" } else { label },
                    fg,
                );
            }
        }

        // Bottom action row (row 4)
        let ay = gy + 4.0 * (key_h + gap) + 4.0;
        let action_h = 38.0;
        let actions = [
            (
                format!("[L1] {}", self.layer.next().label()),
                0.19f32,
                theme::SURFACE_2,
            ),
            ("SPACE".to_string(), 0.27, theme::SURFACE_2),
            ("BKSP".to_string(), 0.16, theme::SURFACE_2),
            ("CLEAR".to_string(), 0.16, theme::SURFACE_2),
            ("DONE".to_string(), 0.22, theme::FINISHED),
        ];
        let total_gap = gap * 4.0;
        let avail = iw - total_gap;
        let mut ax = gx;
        for (i, (label, frac, base_col)) in actions.iter().enumerate() {
            let aw = (avail * frac).round();
            let focused = self.row == 4 && self.col == i;
            let bg = if focused {
                if i == 4 {
                    theme::FINISHED
                } else {
                    theme::ACCENT
                }
            } else if i == 4 {
                theme::FINISHED.with_alpha(48)
            } else {
                *base_col
            };
            let fg = if focused && i == 4 {
                theme::ON_FILL
            } else if focused {
                Rgba::rgb(255, 255, 255)
            } else if i == 4 {
                theme::FINISHED
            } else {
                theme::TEXT
            };
            canvas.fill_round_rect(ax, ay, aw, action_h, 9.0, bg);
            canvas.stroke_round_rect(
                ax,
                ay,
                aw,
                action_h,
                9.0,
                if focused { 2.0 } else { 1.0 },
                if focused { theme::TEXT } else { theme::LINE_2 },
            );
            canvas.draw_text_centered(
                FontKind::SemiBold,
                12.5,
                ax + aw * 0.5,
                ay + 11.0,
                label,
                fg,
            );
            ax += aw + gap;
        }

        // Mini legend at bottom of modal
        let fy = my + mh - 28.0;
        let mut fx = mx + 18.0;
        fx += canvas.draw_button_hint(fx, fy, "A", "Type") + 14.0;
        fx += canvas.draw_button_hint(fx, fy, "X", "Del") + 14.0;
        fx += canvas.draw_button_hint(fx, fy, "Y", "Space") + 14.0;
        fx += canvas.draw_button_hint(fx, fy, "L1", "Case") + 14.0;
        fx += canvas.draw_button_hint(fx, fy, "START", "Submit") + 14.0;
        canvas.draw_button_hint(fx, fy, "B", "Cancel");
    }
}
