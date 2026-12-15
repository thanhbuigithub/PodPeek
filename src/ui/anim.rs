use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum Ease {
    /// Starts fast and settles.
    Out,
    /// Starts slow.
    In,
    /// Overshoots by an amount and comes back.
    Spring(f32),
}

impl Ease {
    fn at(self, t: f32) -> f32 {
        let left = 1.0 - t;
        match self {
            Ease::Out => 1.0 - left.powi(3),
            Ease::In => t.powi(3),
            Ease::Spring(amount) => 1.0 - (left.powi(3) - left * amount * (std::f32::consts::PI * left).sin()),
        }
    }
}

/// A value on its way to another one.
#[derive(Clone, Copy)]
pub struct Tween {
    from: f32,
    to: f32,
    start: Instant,
    length: Duration,
    ease: Ease,
}

impl Tween {
    /// A value that stays put.
    pub fn at(value: f32) -> Tween {
        Tween { from: value, to: value, start: Instant::now(), length: Duration::ZERO, ease: Ease::Out }
    }

    pub fn new(from: f32, to: f32, start: Instant, milliseconds: u64, ease: Ease) -> Tween {
        Tween { from, to, start, length: Duration::from_millis(milliseconds), ease }
    }

    pub fn value(&self, now: Instant) -> f32 {
        if self.is_done(now) {
            return self.to;
        }
        if now <= self.start {
            return self.from;
        }
        let t = (now - self.start).as_secs_f32() / self.length.as_secs_f32();
        self.from + (self.to - self.from) * self.ease.at(t)
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn is_done(&self, now: Instant) -> bool {
        now >= self.start + self.length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tween_starts_late_overshoots_if_springy_and_lands_exactly() {
        let now = Instant::now();
        let after = |ms| now + Duration::from_millis(ms);
        let spring = Tween::new(60.0, 0.0, after(100), 400, Ease::Spring(0.35));
        assert_eq!(spring.value(now), 60.0);
        assert!(spring.value(after(400)) < 0.0, "a spring goes past its target");
        assert_eq!(spring.value(after(500)), 0.0);
        assert!(!spring.is_done(after(499)) && spring.is_done(after(500)));
        assert_eq!(Tween::at(3.0).value(now), 3.0);
    }
}
