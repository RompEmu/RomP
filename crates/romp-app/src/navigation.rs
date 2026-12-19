use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

pub fn move_in_grid(index: usize, total: usize, columns: usize, dir: Dir) -> usize {
    if total == 0 {
        return 0;
    }
    let columns = columns.max(1);
    let index = index.min(total - 1);
    let column = index % columns;
    match dir {
        Dir::Right if column + 1 < columns && index + 1 < total => index + 1,
        Dir::Left if column > 0 => index - 1,
        Dir::Up if index >= columns => index - columns,
        Dir::Down if index + columns < total => index + columns,
        Dir::Down if index / columns < (total - 1) / columns => total - 1,
        _ => index,
    }
}

const REPEAT_DELAY: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(110);

#[derive(Debug, Default)]
pub struct Repeater {
    held: u16,
    since: Option<Instant>,
    last: Option<Instant>,
}

impl Repeater {
    /// Treat the first sample after a game as already held. Closing the game
    /// with the confirm button must not also launch it again from the library.
    pub fn suspend(&mut self) {
        self.held = u16::MAX;
        self.since = None;
        self.last = None;
    }

    pub fn update(&mut self, buttons: u16, repeatable: u16, now: Instant) -> u16 {
        let pressed = buttons & !self.held;
        self.held = buttons;
        let held = buttons & repeatable;
        if held == 0 {
            self.since = None;
            self.last = None;
            return pressed;
        }
        if pressed & repeatable != 0 {
            self.since = Some(now);
            self.last = Some(now);
            return pressed;
        }
        let (Some(since), Some(last)) = (self.since, self.last) else {
            return pressed;
        };
        if now.duration_since(since) >= REPEAT_DELAY && now.duration_since(last) >= REPEAT_EVERY {
            self.last = Some(now);
            return pressed | held;
        }
        pressed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfMove {
    Moved,
    TopBar,
    Stayed,
}

/// Which shelf has focus, and the column each shelf was left at, so coming back lands there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShelfFocus {
    pub row: Option<usize>,
    columns: Vec<usize>,
}

impl ShelfFocus {
    pub fn column(&self, row: usize) -> usize {
        self.columns.get(row).copied().unwrap_or(0)
    }

    pub fn set(&mut self, row: usize, column: usize) {
        if self.columns.len() <= row {
            self.columns.resize(row + 1, 0);
        }
        self.columns[row] = column;
        self.row = Some(row);
    }

    pub fn current(&self) -> Option<(usize, usize)> {
        self.row.map(|row| (row, self.column(row)))
    }

    fn clamped(&self, row: usize, lens: &[usize]) -> usize {
        self.column(row).min(lens[row].saturating_sub(1))
    }

    pub fn step(&mut self, dir: Dir, lens: &[usize]) -> ShelfMove {
        if lens.is_empty() {
            return ShelfMove::Stayed;
        }
        let Some(row) = self.row else {
            if dir != Dir::Down {
                return ShelfMove::Stayed;
            }
            let column = self.clamped(0, lens);
            self.set(0, column);
            return ShelfMove::Moved;
        };
        let row = row.min(lens.len() - 1);
        let column = self.clamped(row, lens);
        match dir {
            Dir::Up if row == 0 => {
                self.row = None;
                ShelfMove::TopBar
            }
            Dir::Up | Dir::Down => {
                let next = if dir == Dir::Up { row - 1 } else { row + 1 };
                if next >= lens.len() {
                    return ShelfMove::Stayed;
                }
                let column = self.clamped(next, lens);
                self.set(next, column);
                ShelfMove::Moved
            }
            Dir::Left if column > 0 => {
                self.set(row, column - 1);
                ShelfMove::Moved
            }
            Dir::Right if column + 1 < lens[row] => {
                self.set(row, column + 1);
                ShelfMove::Moved
            }
            _ => ShelfMove::Stayed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelves_remember_their_column() {
        let lens = [5, 8, 3];
        let mut f = ShelfFocus::default();
        assert_eq!(f.step(Dir::Down, &lens), ShelfMove::Moved);
        assert_eq!(f.current(), Some((0, 0)));
        f.step(Dir::Right, &lens);
        f.step(Dir::Right, &lens);
        f.step(Dir::Down, &lens);
        assert_eq!(f.current(), Some((1, 0)));
        f.step(Dir::Right, &lens);
        f.step(Dir::Up, &lens);
        assert_eq!(f.current(), Some((0, 2)));
        f.step(Dir::Down, &lens);
        assert_eq!(f.current(), Some((1, 1)));
    }

    #[test]
    fn shelves_stop_at_their_ends_and_clamp_short_rows() {
        let lens = [2, 1];
        let mut f = ShelfFocus::default();
        f.set(0, 1);
        assert_eq!(f.step(Dir::Right, &lens), ShelfMove::Stayed);
        f.step(Dir::Down, &lens);
        assert_eq!(f.current(), Some((1, 0)));
        assert_eq!(f.step(Dir::Down, &lens), ShelfMove::Stayed);
        f.set(0, 1);
        f.step(Dir::Down, &lens);
        f.step(Dir::Up, &lens);
        assert_eq!(f.current(), Some((0, 1)));
    }

    #[test]
    fn up_from_the_first_shelf_reaches_the_top_bar() {
        let mut f = ShelfFocus::default();
        f.set(0, 3);
        assert_eq!(f.step(Dir::Up, &[5]), ShelfMove::TopBar);
        assert_eq!(f.row, None);
        f.step(Dir::Down, &[5]);
        assert_eq!(f.current(), Some((0, 3)));
    }

    #[test]
    fn grid_moves_by_rows_and_columns_and_stays_inside() {
        assert_eq!(move_in_grid(0, 10, 4, Dir::Right), 1);
        assert_eq!(move_in_grid(3, 10, 4, Dir::Right), 3);
        assert_eq!(move_in_grid(4, 10, 4, Dir::Left), 4);
        assert_eq!(move_in_grid(5, 10, 4, Dir::Left), 4);
        assert_eq!(move_in_grid(1, 10, 4, Dir::Down), 5);
        assert_eq!(move_in_grid(6, 10, 4, Dir::Down), 9);
        assert_eq!(move_in_grid(9, 10, 4, Dir::Down), 9);
        assert_eq!(move_in_grid(5, 10, 4, Dir::Up), 1);
        assert_eq!(move_in_grid(1, 10, 4, Dir::Up), 1);
        assert_eq!(move_in_grid(9, 10, 4, Dir::Right), 9);
        assert_eq!(move_in_grid(0, 0, 4, Dir::Down), 0);
    }

    #[test]
    fn closing_a_game_does_not_activate_the_focused_action() {
        let now = Instant::now();
        let mut r = Repeater::default();
        let confirm = 1 << 8;
        r.suspend();
        assert_eq!(r.update(confirm, 0, now), 0);
        assert_eq!(r.update(confirm, 0, now), 0);
        assert_eq!(r.update(0, 0, now), 0);
        assert_eq!(r.update(confirm, 0, now), confirm);
    }

    #[test]
    fn held_directions_repeat_after_a_delay() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut r = Repeater::default();
        let up = 1 << 4;
        let a = 1 << 8;
        assert_eq!(r.update(up | a, up, at(0)), up | a);
        assert_eq!(r.update(up | a, up, at(100)), 0);
        assert_eq!(r.update(up | a, up, at(450)), up);
        assert_eq!(r.update(up | a, up, at(500)), 0);
        assert_eq!(r.update(up | a, up, at(570)), up);
        assert_eq!(r.update(0, up, at(600)), 0);
        assert_eq!(r.update(a, up, at(610)), a);
    }
}
