use std::time::{Duration, Instant};

pub struct Countdown {
    duration: Duration,
    remaining: Duration,
    deadline: Option<Instant>,
    ended: bool,
}

impl Default for Countdown {
    fn default() -> Self {
        let duration = Duration::from_secs(300);
        Self { duration, remaining: duration, deadline: None, ended: false }
    }
}

impl Countdown {
    pub fn toggle(&mut self, entry: &str, now: Instant) -> Result<(), &'static str> {
        if self.deadline.is_some() {
            self.tick(now);
            self.deadline = None;
            return Ok(());
        }
        let duration = parse(entry).ok_or("Saisis une durée de 0:01 à 99:59.")?;
        if self.duration != duration || self.remaining.is_zero() {
            self.duration = duration;
            self.remaining = duration;
        }
        self.ended = false;
        self.deadline = now.checked_add(self.remaining);
        Ok(())
    }

    pub fn reset(&mut self, entry: &str) -> Result<(), &'static str> {
        self.duration = parse(entry).ok_or("Saisis une durée de 0:01 à 99:59.")?;
        self.remaining = self.duration;
        self.deadline = None;
        self.ended = false;
        Ok(())
    }

    pub fn tick(&mut self, now: Instant) {
        if let Some(deadline) = self.deadline {
            self.remaining = deadline.saturating_duration_since(now);
            if self.remaining.is_zero() {
                self.deadline = None;
                self.ended = true;
            }
        }
    }

    pub fn display(&self) -> String {
        let seconds = self.remaining.as_secs() + u64::from(self.remaining.subsec_nanos() > 0);
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }

    pub fn running(&self) -> bool { self.deadline.is_some() }
    pub fn ended(&self) -> bool { self.ended }
}

fn parse(entry: &str) -> Option<Duration> {
    let (minutes, seconds) = if let Some((minutes, seconds)) = entry.trim().split_once(':') {
        (minutes.parse::<u64>().ok()?, seconds.parse::<u64>().ok()?)
    } else {
        (entry.trim().parse::<u64>().ok()?, 0)
    };
    (minutes <= 99 && seconds <= 59 && minutes + seconds > 0)
        .then(|| Duration::from_secs(minutes * 60 + seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_pauses_resumes_and_finishes_at_its_deadline() {
        let start = Instant::now();
        let mut clock = Countdown::default();
        clock.toggle("0:07", start).unwrap();
        clock.toggle("0:07", start + Duration::from_secs(3)).unwrap();
        assert!(!clock.running());
        assert_eq!(clock.display(), "00:04");
        clock.toggle("0:07", start + Duration::from_secs(20)).unwrap();
        clock.tick(start + Duration::from_secs(23));
        assert_eq!(clock.display(), "00:01");
        clock.tick(start + Duration::from_secs(24));
        assert!(clock.ended());
        assert_eq!(clock.display(), "00:00");
    }
}
