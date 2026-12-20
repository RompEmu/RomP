use slint::winit_030::winit::event::{
    DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent,
};
use slint::winit_030::winit::event_loop::ActiveEventLoop;
use slint::winit_030::winit::window::{CursorGrabMode, Window, WindowId};
use slint::winit_030::{CustomApplicationHandler, EventResult, WinitWindowAccessor};
use std::cell::{Cell, RefCell};

#[derive(Debug, Default, PartialEq)]
pub struct Motion {
    x: f64,
    y: f64,
    remainder: [f64; 2],
}

impl Motion {
    pub fn add(&mut self, dx: f64, dy: f64) {
        self.x += dx;
        self.y += dy;
    }

    pub fn take(&mut self, speed: u16) -> (i16, i16) {
        // Keep fractions in hundredths of an output step across frames.
        let split = |raw: &mut f64, remainder: &mut f64| {
            let scaled = std::mem::take(raw) * f64::from(speed) + *remainder;
            let whole = (scaled / 100.0).trunc();
            let clamped = whole.clamp(f64::from(i16::MIN), f64::from(i16::MAX));
            *remainder = if clamped == whole {
                scaled - whole * 100.0
            } else {
                0.0
            };
            clamped as i16
        };
        (
            split(&mut self.x, &mut self.remainder[0]),
            split(&mut self.y, &mut self.remainder[1]),
        )
    }
}

type BackHandler = Box<dyn Fn(WindowId)>;
type ExitHandler = Box<dyn Fn()>;

thread_local! {
    static MOTION: RefCell<Motion> = RefCell::default();
    static CAPTURED: Cell<bool> = const { Cell::new(false) };
    static ON_BACK: RefCell<Option<BackHandler>> = RefCell::new(None);
    static ON_EXIT: RefCell<Option<ExitHandler>> = RefCell::new(None);
}

pub struct RawMouse;

impl CustomApplicationHandler for RawMouse {
    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) -> EventResult {
        if let DeviceEvent::MouseMotion { delta } = event {
            if CAPTURED.get() {
                MOTION.with_borrow_mut(|m| m.add(delta.0, delta.1));
            }
        }
        EventResult::Propagate
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) -> EventResult {
        ON_EXIT.with_borrow(|f| {
            if let Some(f) = f {
                f();
            }
        });
        EventResult::Propagate
    }

    fn window_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        window_id: WindowId,
        _winit_window: Option<&Window>,
        _slint_window: Option<&slint::Window>,
        event: &WindowEvent,
    ) -> EventResult {
        if let WindowEvent::ScaleFactorChanged { .. } = event {
            crate::scale::system_changed(window_id);
        } else {
            crate::scale::window_event();
        }
        if let WindowEvent::MouseInput {
            state: ElementState::Pressed,
            button: MouseButton::Back,
            ..
        } = event
        {
            ON_BACK.with_borrow(|f| {
                if let Some(f) = f {
                    f(window_id);
                }
            });
        }
        EventResult::Propagate
    }
}

pub fn on_exit(f: impl Fn() + 'static) {
    ON_EXIT.set(Some(Box::new(f)));
}

pub fn on_back_button(f: impl Fn(WindowId) + 'static) {
    ON_BACK.set(Some(Box::new(f)));
}

pub fn window_id(window: &slint::Window) -> Option<WindowId> {
    window.with_winit_window(slint::winit_030::winit::window::Window::id)
}

pub fn take_motion(speed: u16) -> (i16, i16) {
    MOTION.with_borrow_mut(|m| m.take(speed))
}

pub fn capture(window: &slint::Window, on: bool) {
    window.with_winit_window(|w| {
        if on {
            let grabbed = w
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| w.set_cursor_grab(CursorGrabMode::Confined));
            if let Err(e) = grabbed {
                tracing::warn!("could not capture the mouse: {e}");
            }
        } else {
            let _ = w.set_cursor_grab(CursorGrabMode::None);
        }
        w.set_cursor_visible(!on);
    });
    CAPTURED.set(on);
    MOTION.with_borrow_mut(|m| *m = Motion::default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_motion_accumulates_and_fast_motion_scales_both_axes() {
        let mut m = Motion::default();
        for _ in 0..9 {
            m.add(1.0, -1.0);
            assert_eq!(m.take(10), (0, 0));
        }
        m.add(1.0, -1.0);
        assert_eq!(m.take(10), (1, -1));
        m.add(-2.0, 4.0);
        assert_eq!(m.take(250), (-5, 10));
        assert_eq!(m.take(250), (0, 0));
    }

    #[test]
    fn motion_is_reported_in_whole_steps_and_keeps_the_remainder() {
        let mut m = Motion::default();
        m.add(1.4, -0.6);
        m.add(0.4, -0.6);
        assert_eq!(m.take(100), (1, -1));
        m.add(0.3, 0.0);
        assert_eq!(m.take(100), (1, 0));
        assert_eq!(m.take(100), (0, 0));
        m.add(1e9, -1e9);
        assert_eq!(m.take(100), (i16::MAX, i16::MIN));
    }
}
