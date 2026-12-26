use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    A,
    B,
    X,
    Y,
    L1,
    R1,
    L2,
    R2,
    Start,
    Select,
    Menu,
}

#[derive(Debug, Clone)]
pub enum InputEvent {
    Press(Button),
    TextChar(char),
    Backspace,
    Quit,
}

/// Handles snappy console-style D-pad auto-repeat (250ms initial delay, 75ms repeat).
pub struct RepeatTracker {
    held: HashMap<Button, (Instant, Instant)>,
    initial_delay: Duration,
    repeat_interval: Duration,
}

impl RepeatTracker {
    pub fn new() -> Self {
        Self {
            held: HashMap::new(),
            initial_delay: Duration::from_millis(250),
            repeat_interval: Duration::from_millis(75),
        }
    }

    pub fn on_down(&mut self, btn: Button) -> bool {
        let now = Instant::now();
        if self.held.contains_key(&btn) {
            return false;
        }
        self.held.insert(btn, (now, now));
        true
    }

    pub fn on_up(&mut self, btn: Button) {
        self.held.remove(&btn);
    }

    pub fn poll_repeats(&mut self) -> Vec<Button> {
        let now = Instant::now();
        let mut fired = Vec::new();
        for (&btn, (first, last)) in self.held.iter_mut() {
            if !matches!(
                btn,
                Button::Up | Button::Down | Button::Left | Button::Right
            ) {
                continue;
            }
            if now.duration_since(*first) >= self.initial_delay
                && now.duration_since(*last) >= self.repeat_interval
            {
                *last = now;
                fired.push(btn);
            }
        }
        fired
    }
}
