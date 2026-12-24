use std::{hash::{BuildHasher, Hasher}, time::{Duration, Instant}};

#[derive(Default)]
pub struct Classroom {
    pub stopwatch: Stopwatch,
    pub slideshow: Slideshow,
    pub drawing: Drawing,
}

#[derive(Default)]
pub struct Stopwatch {
    elapsed: Duration,
    start: Option<Instant>,
}

impl Stopwatch {
    pub fn toggle(&mut self, now: Instant) {
        if let Some(start) = self.start.take() {
            self.elapsed += now.saturating_duration_since(start);
        } else {
            self.start = Some(now);
        }
    }

    pub fn running(&self) -> bool { self.start.is_some() }

    pub fn elapsed(&self, now: Instant) -> Duration {
        self.elapsed + self.start.map_or(Duration::ZERO, |start| now.saturating_duration_since(start))
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct DrawingList {
    pub title: String,
    pub names: String,
}

#[derive(Default)]
pub struct Drawing {
    names: Vec<String>,
    remaining: Vec<usize>,
}

pub fn saved_names(input: &str) -> String {
    input.lines().map(str::trim).filter(|name| !name.is_empty()).take(500)
        .map(|name| name.chars().take(100).collect::<String>()).collect::<Vec<_>>().join("\n")
}

impl Drawing {
    pub fn spin(&mut self, input: &str) -> Option<(Vec<String>, usize)> {
        let names = saved_names(input).lines().map(str::to_owned).collect::<Vec<_>>();
        if names != self.names {
            self.names = names;
            self.remaining = (0..self.names.len()).collect();
        }
        let length = self.remaining.len();
        if length == 0 { return None; }
        let hash = std::collections::hash_map::RandomState::new().build_hasher().finish() as usize;
        let winner = hash % length;
        let names = self.remaining.iter().map(|&index| self.names[index].clone()).collect();
        self.remaining.swap_remove(winner);
        Some((names, winner))
    }

    pub fn reset(&mut self) {
        self.remaining = (0..self.names.len()).collect();
    }
}

pub struct WheelSpin {
    pub art: tiny_skia::Pixmap,
    pub result: String,
    start: Instant,
    end_angle: f32,
}

impl WheelSpin {
    pub fn new(art: tiny_skia::Pixmap, result: String, winner: usize, count: usize, now: Instant) -> Self {
        let end_angle = std::f32::consts::TAU * (6.0 - (winner as f32 + 0.5) / count as f32);
        Self { art, result, start: now, end_angle }
    }

    pub fn frame(&self, now: Instant) -> (f32, bool) {
        let progress = (now.saturating_duration_since(self.start).as_secs_f32() / 3.2).min(1.0);
        let easing = 1.0 - (1.0 - progress).powi(3);
        (self.end_angle * easing, progress >= 1.0)
    }
}

#[derive(Default)]
pub struct Slideshow {
    range: Option<(usize, usize)>,
    duration: Duration,
    deadline: Option<Instant>,
    paused: Duration,
    repeat: bool,
    finished: bool,
}

impl Slideshow {
    pub fn start(&mut self, now: Instant, first: usize, last: usize, seconds: u64, repeat: bool) {
        let duration = Duration::from_secs(seconds.clamp(1, 3600));
        *self = Self { range: Some((first, last)), duration, deadline: Some(now + duration),
            paused: Duration::ZERO, repeat, finished: false };
    }

    pub fn active(&self) -> bool { self.range.is_some() && !self.finished }
    pub fn finished(&self) -> bool { self.finished }

    pub fn restart(&mut self, now: Instant) -> Option<usize> {
        let (first, _) = self.range?;
        self.finished = false;
        self.paused = Duration::ZERO;
        self.deadline = Some(now + self.duration);
        Some(first)
    }
    pub fn running(&self) -> bool { self.deadline.is_some() }

    pub fn remaining(&self, now: Instant) -> Duration {
        self.deadline.map_or(self.paused, |deadline| deadline.saturating_duration_since(now))
    }

    pub fn toggle(&mut self, now: Instant) {
        if !self.active() { return; }
        if let Some(deadline) = self.deadline.take() {
            self.paused = deadline.saturating_duration_since(now);
        } else {
            self.deadline = Some(now + self.paused);
        }
    }

    pub fn advance(&mut self, page: usize, now: Instant) -> Option<usize> {
        let (first, last) = self.range?;
        if self.deadline.is_none_or(|deadline| now < deadline) { return None; }
        let next = if page < last { page + 1 } else if self.repeat { first } else {
            self.deadline = None;
            self.paused = Duration::ZERO;
            self.finished = true;
            return None;
        };
        self.deadline = Some(now + self.duration);
        Some(next)
    }

    pub fn nudge(&mut self, page: usize, forward: bool, now: Instant) -> Option<usize> {
        let (first, last) = self.range?;
        let next = if forward { page.saturating_add(1).min(last) } else { page.saturating_sub(1).max(first) };
        if self.running() { self.deadline = Some(now + self.duration); } else { self.paused = self.duration; }
        Some(next)
    }
}

pub fn time_label(seconds: u64) -> String { format!("{:02}:{:02}", seconds / 60, seconds % 60) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slideshow_pauses_and_stops_at_the_last_page() {
        let now = Instant::now();
        let sec = |seconds| now + Duration::from_secs(seconds);
        let mut slides = Slideshow::default();
        slides.start(now, 1, 3, 5, false);
        assert_eq!(slides.advance(1, sec(4)), None);
        slides.toggle(sec(4));
        assert_eq!(slides.advance(1, sec(15)), None);
        slides.toggle(sec(15));
        assert_eq!(slides.advance(1, sec(16)), Some(2));
        assert_eq!(slides.advance(2, sec(21)), Some(3));
        assert_eq!(slides.advance(3, sec(26)), None);
        assert!(!slides.active());
    }
    #[test]
    fn drawing_does_not_repeat_before_reset() {
        let mut drawing = Drawing::default();
        let (names, winner) = drawing.spin("Lina\nNoé").unwrap();
        let (rest, last) = drawing.spin("Lina\nNoé").unwrap();
        assert_ne!(rest[last], names[winner]);
        assert_eq!(drawing.spin("Lina\nNoé"), None);
        drawing.reset();
        assert!(drawing.spin("Lina\nNoé").is_some());
    }
}
