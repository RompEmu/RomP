//! A pointer moved with a controller's right stick, for Big Picture mode.

use std::time::{Duration, Instant};

/// How far the stick has to be pushed before the pointer moves.
pub const DEAD_ZONE: f32 = 0.2;
/// Logical pixels a second at full push.
pub const TOP_SPEED: f32 = 1100.0;
pub const REST: Duration = crate::mouse::POINTER_REST;
/// How hard the stick has to be pushed against the top or bottom edge to ask for more.
pub const SCROLL_PUSH: f32 = 0.5;
/// How often a push held against an edge scrolls.
pub const SCROLL_EVERY: Duration = Duration::from_millis(220);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Left,
    Right,
}

/// What the window is to be told after a tick, in order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Moved,
    Pressed(Click),
    Released(Click),
    /// The pointer went away, so nothing is under it any more.
    Left,
    /// The stick is held against the top or bottom edge: what is on screen is to move on a step.
    Scrolled {
        down: bool,
    },
}

#[derive(Debug, Default)]
pub struct StickPointer {
    pub x: f32,
    pub y: f32,
    shown: bool,
    placed: bool,
    last: Option<Instant>,
    held: [bool; 2],
    /// Whether it was showing after the last tick, to tell the moment it goes.
    seen: bool,
    /// Since when the stick has been held against an edge, or since the last scroll it asked for.
    against_edge: Option<Instant>,
}

/// How fast the pointer goes for a push of `amount` (0 to 1) of the stick, as a share of top speed:
/// nothing inside the dead zone, then slow for small pushes so small controls can be hit.
pub fn speed(amount: f32) -> f32 {
    let past = ((amount - DEAD_ZONE) / (1.0 - DEAD_ZONE)).clamp(0.0, 1.0);
    past * past
}

impl StickPointer {
    pub fn visible(&self, now: Instant) -> bool {
        self.shown && self.last.is_some_and(|t| now.duration_since(t) < REST)
    }

    /// One tick: the stick's push (-1 to 1 each way, down and right positive), which of the left
    /// and right click buttons are held, whether the D-pad was used, the time since the last tick
    /// and the window's size.
    pub fn tick(
        &mut self,
        stick: (f32, f32),
        clicks: [bool; 2],
        dpad: bool,
        elapsed: Duration,
        size: (f32, f32),
        now: Instant,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        if dpad {
            self.shown = false;
        }
        let amount = stick.0.hypot(stick.1).min(1.0);
        let share = speed(amount);
        if share > 0.0 {
            if !self.placed {
                (self.x, self.y) = (size.0 / 2.0, size.1 / 2.0);
                self.placed = true;
            }
            let step = TOP_SPEED * share * elapsed.as_secs_f32() / amount;
            self.x = (self.x + stick.0 * step).clamp(0.0, (size.0 - 1.0).max(0.0));
            self.y = (self.y + stick.1 * step).clamp(0.0, (size.1 - 1.0).max(0.0));
            self.shown = true;
            self.last = Some(now);
            events.push(Event::Moved);
        }
        let bottom = (size.1 - 1.0).max(0.0);
        let down = stick.1 >= SCROLL_PUSH && self.y >= bottom;
        let up = stick.1 <= -SCROLL_PUSH && self.y <= 0.0;
        if share > 0.0 && (down || up) {
            match self.against_edge {
                Some(since) if now.duration_since(since) >= SCROLL_EVERY => {
                    self.against_edge = Some(now);
                    events.push(Event::Scrolled { down });
                }
                Some(_) => {}
                None => self.against_edge = Some(now),
            }
        } else {
            self.against_edge = None;
        }
        let visible = self.visible(now);
        for (i, click) in [Click::Left, Click::Right].into_iter().enumerate() {
            let down = clicks[i] && visible;
            if down && !self.held[i] {
                // A press keeps the pointer from fading under the finger.
                self.last = Some(now);
                events.push(Event::Pressed(click));
            } else if !down && self.held[i] {
                events.push(Event::Released(click));
            }
            self.held[i] = down;
        }
        if self.seen && !visible {
            events.push(Event::Left);
        }
        self.seen = visible;
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: Duration = Duration::from_millis(16);
    const SIZE: (f32, f32) = (1280.0, 720.0);

    fn pushed(p: &mut StickPointer, stick: (f32, f32), now: Instant) -> Vec<Event> {
        p.tick(stick, [false, false], false, TICK, SIZE, now)
    }

    #[test]
    fn a_resting_stick_moves_nothing_and_shows_nothing() {
        let mut p = StickPointer::default();
        let now = Instant::now();
        assert_eq!(pushed(&mut p, (0.1, -0.1), now), []);
        assert!(!p.visible(now));
        assert_eq!(speed(DEAD_ZONE), 0.0);
        assert_eq!(speed(1.0), 1.0);
        assert!(speed(0.6) < 0.3, "half a push is well under half speed");
    }

    #[test]
    fn the_pointer_starts_in_the_middle_and_follows_the_stick() {
        let mut p = StickPointer::default();
        let now = Instant::now();
        assert_eq!(pushed(&mut p, (1.0, 0.0), now), [Event::Moved]);
        assert!(p.visible(now));
        assert!((p.x - (640.0 + TOP_SPEED * 0.016)).abs() < 0.01);
        assert_eq!(p.y, 360.0);
        pushed(&mut p, (0.0, -1.0), now);
        assert!(p.y < 360.0, "up on the stick is up on the screen");
    }

    #[test]
    fn the_pointer_stays_inside_the_window() {
        let mut p = StickPointer::default();
        let now = Instant::now();
        for _ in 0..200 {
            pushed(&mut p, (1.0, 1.0), now);
        }
        assert_eq!((p.x, p.y), (1279.0, 719.0));
    }

    #[test]
    fn pushing_on_against_the_top_or_bottom_edge_scrolls_at_a_steady_pace() {
        let mut p = StickPointer::default();
        let start = Instant::now();
        let scrolls = |events: Vec<Event>| -> Vec<Event> {
            events
                .into_iter()
                .filter(|e| matches!(e, Event::Scrolled { .. }))
                .collect()
        };
        for _ in 0..200 {
            pushed(&mut p, (0.0, 1.0), start);
        }
        assert_eq!(p.y, 719.0);
        let down = [Event::Scrolled { down: true }];
        assert_eq!(scrolls(pushed(&mut p, (0.0, 1.0), start)), []);
        assert_eq!(
            scrolls(pushed(&mut p, (0.0, 1.0), start + SCROLL_EVERY)),
            down
        );
        assert_eq!(
            scrolls(pushed(&mut p, (0.0, 1.0), start + SCROLL_EVERY + TICK)),
            []
        );
        assert_eq!(
            scrolls(pushed(&mut p, (0.0, 1.0), start + SCROLL_EVERY * 2)),
            down
        );
        // Along the edge, or only leaning on it, is not asking for more.
        let later = start + SCROLL_EVERY * 4;
        assert_eq!(scrolls(pushed(&mut p, (1.0, 0.0), later)), []);
        assert_eq!(
            scrolls(pushed(&mut p, (0.0, 0.3), later + SCROLL_EVERY)),
            []
        );
        for _ in 0..200 {
            pushed(&mut p, (0.0, -1.0), later);
        }
        assert_eq!(p.y, 0.0);
        assert_eq!(
            scrolls(pushed(&mut p, (0.0, -1.0), later + SCROLL_EVERY)),
            [Event::Scrolled { down: false }]
        );
    }

    #[test]
    fn it_fades_after_resting_and_hides_at_once_for_the_dpad() {
        let mut p = StickPointer::default();
        let start = Instant::now();
        pushed(&mut p, (1.0, 0.0), start);
        assert!(p.visible(start + REST - TICK));
        assert_eq!(pushed(&mut p, (0.0, 0.0), start + REST), [Event::Left]);
        pushed(&mut p, (1.0, 0.0), start + REST);
        let events = p.tick((0.0, 0.0), [false, false], true, TICK, SIZE, start + REST);
        assert_eq!(events, [Event::Left]);
        assert!(!p.visible(start + REST));
    }

    #[test]
    fn clicks_count_only_while_the_pointer_shows() {
        let mut p = StickPointer::default();
        let now = Instant::now();
        assert_eq!(
            p.tick((0.0, 0.0), [true, false], false, TICK, SIZE, now),
            []
        );
        p.tick((0.0, 0.0), [false, false], false, TICK, SIZE, now);
        pushed(&mut p, (1.0, 0.0), now);
        assert_eq!(
            p.tick((0.0, 0.0), [true, false], false, TICK, SIZE, now),
            [Event::Pressed(Click::Left)]
        );
        assert_eq!(
            p.tick((0.0, 0.0), [true, false], false, TICK, SIZE, now),
            []
        );
        assert_eq!(
            p.tick((0.0, 0.0), [false, true], false, TICK, SIZE, now),
            [Event::Released(Click::Left), Event::Pressed(Click::Right)]
        );
    }

    #[test]
    fn a_held_click_is_let_go_when_the_pointer_goes() {
        let mut p = StickPointer::default();
        let now = Instant::now();
        pushed(&mut p, (1.0, 0.0), now);
        p.tick((0.0, 0.0), [true, false], false, TICK, SIZE, now);
        assert_eq!(
            p.tick((0.0, 0.0), [true, false], true, TICK, SIZE, now),
            [Event::Released(Click::Left), Event::Left]
        );
    }
}
