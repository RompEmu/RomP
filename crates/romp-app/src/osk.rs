use crate::navigation::Dir;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Letters,
    Symbols,
    Address,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cap {
    Text(&'static str),
    Shift,
    Layout,
    Space,
    Delete,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Typed {
    Insert(String),
    Delete,
    Done,
    Nothing,
}

const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl'", "zxcvbnm,.-"];
const SYMBOLS: [&str; 4] = ["1234567890", "!@#$%^&*()", "-_=+[]{};:", "/\\?<>,.~|\""];
const ADDRESS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"];
impl Layout {
    fn next(self) -> Self {
        match self {
            Self::Letters => Self::Symbols,
            Self::Symbols => Self::Address,
            Self::Address => Self::Letters,
        }
    }

    /// What the key that changes layout says: the layout it leads to.
    pub fn next_label(self) -> &'static str {
        match self.next() {
            Self::Letters => "ABC",
            Self::Symbols => "?123",
            Self::Address => ".:/",
        }
    }
}

const ADDRESS_TOP: [&str; 6] = [".local", ":", "/", ".", "-", "_"];
const BOTTOM: [Cap; 5] = [Cap::Shift, Cap::Layout, Cap::Space, Cap::Delete, Cap::Done];

/// Every key on a row of one-character keys; all of them are ASCII.
fn keys(row: &'static str) -> Vec<Cap> {
    (0..row.len()).map(|i| Cap::Text(&row[i..i + 1])).collect()
}

#[derive(Debug, Clone)]
pub struct Keyboard {
    pub layout: Layout,
    pub shift: bool,
    pub row: usize,
    pub col: usize,
}

impl Keyboard {
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            shift: false,
            row: 0,
            col: 0,
        }
    }

    pub fn rows(&self) -> Vec<Vec<Cap>> {
        let mut rows: Vec<Vec<Cap>> = match self.layout {
            Layout::Letters => LETTERS.iter().map(|r| keys(r)).collect(),
            Layout::Symbols => SYMBOLS.iter().map(|r| keys(r)).collect(),
            Layout::Address => std::iter::once(ADDRESS_TOP.iter().map(|t| Cap::Text(t)).collect())
                .chain(ADDRESS.iter().map(|r| keys(r)))
                .collect(),
        };
        rows.push(BOTTOM.to_vec());
        rows
    }

    pub fn focused(&self) -> Cap {
        self.rows()[self.row][self.col]
    }

    fn clamp(&mut self) {
        let rows = self.rows();
        self.row = self.row.min(rows.len() - 1);
        self.col = self.col.min(rows[self.row].len() - 1);
    }

    pub fn step(&mut self, dir: Dir) {
        let rows = self.rows();
        let len = rows[self.row].len();
        match dir {
            Dir::Left => self.col = (self.col + len - 1) % len,
            Dir::Right => self.col = (self.col + 1) % len,
            Dir::Up => self.row = self.row.saturating_sub(1),
            Dir::Down => self.row = (self.row + 1).min(rows.len() - 1),
        }
        self.clamp();
    }

    /// Moves to the key at `row` and `col`, or the nearest one there is.
    pub fn focus(&mut self, row: usize, col: usize) {
        self.row = row;
        self.col = col;
        self.clamp();
    }

    pub fn cycle(&mut self) {
        self.layout = self.layout.next();
        self.shift = false;
        self.clamp();
    }

    pub fn press(&mut self) -> Typed {
        match self.focused() {
            cap @ Cap::Text(_) => {
                let typed = shown(cap, self.shift);
                self.shift = false;
                Typed::Insert(typed)
            }
            Cap::Shift => {
                self.shift = !self.shift;
                Typed::Nothing
            }
            Cap::Layout => {
                self.cycle();
                Typed::Nothing
            }
            Cap::Space => Typed::Insert(" ".into()),
            Cap::Delete => Typed::Delete,
            Cap::Done => Typed::Done,
        }
    }
}

/// What a key types, capitalised under shift.
pub fn shown(cap: Cap, shift: bool) -> String {
    match cap {
        Cap::Text(t) if shift => t.to_uppercase(),
        Cap::Text(t) => t.to_string(),
        _ => String::new(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OskAction {
    Move(Dir),
    Press,
    Delete,
    Space,
    Cycle,
    CursorLeft,
    CursorRight,
    Done,
    Nothing,
}

pub fn osk_action(button: u32) -> OskAction {
    use crate::input::{A, B, DOWN, L, LEFT, R, RIGHT, START, UP, X, Y};
    match button {
        UP => OskAction::Move(Dir::Up),
        DOWN => OskAction::Move(Dir::Down),
        LEFT => OskAction::Move(Dir::Left),
        RIGHT => OskAction::Move(Dir::Right),
        A => OskAction::Press,
        B => OskAction::Delete,
        Y => OskAction::Space,
        X => OskAction::Cycle,
        L => OskAction::CursorLeft,
        R => OskAction::CursorRight,
        START => OskAction::Done,
        _ => OskAction::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_can_be_picked_directly() {
        let mut k = Keyboard::new(Layout::Letters);
        k.focus(1, 2);
        assert_eq!((k.row, k.col), (1, 2));
        assert_eq!(k.press(), Typed::Insert("e".into()));
        k.focus(99, 99);
        assert_eq!(k.press(), Typed::Done, "past the end is the last key");
    }

    #[test]
    fn the_layout_key_names_the_layout_it_leads_to() {
        let mut k = Keyboard::new(Layout::Letters);
        assert_eq!(k.layout.next_label(), "?123");
        k.cycle();
        assert_eq!(k.layout.next_label(), ".:/");
        k.cycle();
        assert_eq!(k.layout.next_label(), "ABC");
    }
    use crate::navigation::Dir;

    #[test]
    fn moving_wraps_along_a_row_and_stops_at_the_top() {
        let mut k = Keyboard::new(Layout::Letters);
        k.step(Dir::Left);
        assert_eq!((k.row, k.col), (0, 9));
        k.step(Dir::Right);
        assert_eq!((k.row, k.col), (0, 0));
        k.step(Dir::Up);
        assert_eq!(k.row, 0);
    }

    #[test]
    fn moving_down_onto_a_shorter_row_lands_on_its_last_key() {
        let mut k = Keyboard::new(Layout::Letters);
        k.col = 9;
        for _ in 0..4 {
            k.step(Dir::Down);
        }
        assert_eq!(k.focused(), Cap::Done);
        k.step(Dir::Down);
        assert_eq!(k.row, 4);
    }

    #[test]
    fn letters_type_and_shift_capitalises_one() {
        let mut k = Keyboard::new(Layout::Letters);
        k.row = 1;
        assert_eq!(k.press(), Typed::Insert("q".into()));
        k.row = 4;
        k.col = 0;
        assert_eq!(k.press(), Typed::Nothing);
        assert!(k.shift);
        k.row = 1;
        assert_eq!(k.press(), Typed::Insert("Q".into()));
        assert_eq!(k.press(), Typed::Insert("q".into()));
    }

    #[test]
    fn the_bottom_row_spaces_deletes_and_finishes() {
        let mut k = Keyboard::new(Layout::Letters);
        k.row = 4;
        k.col = 2;
        assert_eq!(k.press(), Typed::Insert(" ".into()));
        k.col = 3;
        assert_eq!(k.press(), Typed::Delete);
        k.col = 4;
        assert_eq!(k.press(), Typed::Done);
    }

    #[test]
    fn layouts_cycle_and_keep_the_focus_on_the_keyboard() {
        let mut k = Keyboard::new(Layout::Letters);
        k.shift = true;
        k.cycle();
        assert_eq!(k.layout, Layout::Symbols);
        assert!(!k.shift);
        k.row = 3;
        k.col = 9;
        k.cycle();
        assert_eq!(k.layout, Layout::Address);
        assert_eq!((k.row, k.col), (3, 8));
        k.cycle();
        assert_eq!(k.layout, Layout::Letters);
    }

    #[test]
    fn the_address_layout_starts_with_what_addresses_need() {
        let mut k = Keyboard::new(Layout::Address);
        assert_eq!(k.press(), Typed::Insert(".local".into()));
        k.col = 1;
        assert_eq!(k.press(), Typed::Insert(":".into()));
        assert_eq!(k.rows().len(), 6);
    }

    #[test]
    fn controller_buttons_on_the_keyboard() {
        use crate::input::{A, B, DOWN, L, R, START, X, Y};
        assert_eq!(osk_action(DOWN), OskAction::Move(Dir::Down));
        assert_eq!(osk_action(A), OskAction::Press);
        assert_eq!(osk_action(B), OskAction::Delete);
        assert_eq!(osk_action(Y), OskAction::Space);
        assert_eq!(osk_action(X), OskAction::Cycle);
        assert_eq!(osk_action(L), OskAction::CursorLeft);
        assert_eq!(osk_action(R), OskAction::CursorRight);
        assert_eq!(osk_action(START), OskAction::Done);
    }

    #[test]
    fn every_row_has_keys() {
        for layout in [Layout::Letters, Layout::Symbols, Layout::Address] {
            assert!(Keyboard::new(layout).rows().iter().all(|r| !r.is_empty()));
        }
    }
}
