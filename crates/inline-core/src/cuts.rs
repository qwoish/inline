//! Cutting a recording into pieces and leaving some out. Only a plan: the file is made when
//! it's saved (inline-record), and the first one stays as it is.

/// The shortest a piece gets, in seconds.
const LEAST: f64 = 0.1;

/// One piece of the video, in seconds from its start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub from: f64,
    pub to: f64,
    pub kept: bool,
}

/// The pieces of one video, in order, without gaps between them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cuts {
    pieces: Vec<Piece>,
    /// What it was before each change, for undo.
    before: Vec<Vec<Piece>>,
    /// What undo took back, for redo. A new change empties it.
    after: Vec<Vec<Piece>>,
}

impl Cuts {
    /// The whole video as one piece.
    pub fn new(length: f64) -> Self {
        Self {
            pieces: vec![Piece {
                from: 0.0,
                to: length.max(0.0),
                kept: true,
            }],
            before: Vec::new(),
            after: Vec::new(),
        }
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// The piece at this moment.
    pub fn piece_at(&self, at: f64) -> usize {
        self.pieces
            .iter()
            .position(|p| at < p.to)
            .unwrap_or(self.pieces.len().saturating_sub(1))
    }

    fn change(&mut self, to: Vec<Piece>) {
        let was = std::mem::replace(&mut self.pieces, to);
        self.before.push(was);
        self.after.clear();
    }

    /// Cuts in two here. `false` when there's a cut or an end right beside it already.
    pub fn cut(&mut self, at: f64) -> bool {
        let i = self.piece_at(at);
        let Some(p) = self.pieces.get(i).copied() else {
            return false;
        };
        if at - p.from < LEAST || p.to - at < LEAST {
            return false;
        }
        let mut to = self.pieces.clone();
        to[i].to = at;
        to.insert(i + 1, Piece { from: at, ..p });
        self.change(to);
        true
    }

    /// Leaves a piece out, or takes it back in. The last one left can't go.
    pub fn flip(&mut self, i: usize) -> bool {
        let kept = self.pieces.iter().filter(|p| p.kept).count();
        let Some(p) = self.pieces.get(i) else {
            return false;
        };
        if p.kept && kept == 1 {
            return false;
        }
        let mut to = self.pieces.clone();
        to[i].kept = !to[i].kept;
        self.change(to);
        true
    }

    pub fn undo(&mut self) -> bool {
        match self.before.pop() {
            Some(was) => {
                self.after.push(std::mem::replace(&mut self.pieces, was));
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.after.pop() {
            Some(then) => {
                self.before.push(std::mem::replace(&mut self.pieces, then));
                true
            }
            None => false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.before.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.after.is_empty()
    }

    /// Whether anything is left out, so there's something to save.
    pub fn leaves_out(&self) -> bool {
        self.pieces.iter().any(|p| !p.kept)
    }

    /// The parts that stay, those that touch as one.
    pub fn kept(&self) -> Vec<(f64, f64)> {
        let mut out: Vec<(f64, f64)> = Vec::new();
        for p in self.pieces.iter().filter(|p| p.kept) {
            match out.last_mut() {
                Some(last) if last.1 == p.from => last.1 = p.to,
                _ => out.push((p.from, p.to)),
            }
        }
        out
    }

    /// How long what stays is.
    pub fn length(&self) -> f64 {
        self.kept().iter().map(|(a, b)| b - a).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_makes_two_and_dropping_one_leaves_the_rest() {
        let mut c = Cuts::new(18.0);
        assert!(!c.leaves_out() && !c.can_undo());
        assert!(c.cut(4.0) && c.cut(9.0));
        assert_eq!(c.pieces().len(), 3);
        // Right beside a cut or an end there's nothing to cut.
        assert!(!c.cut(4.05) && !c.cut(0.02) && !c.cut(17.95));
        // Cuts alone change nothing: it plays and saves as it was.
        assert_eq!(c.kept(), [(0.0, 18.0)]);
        assert!(c.flip(1));
        assert_eq!(c.kept(), [(0.0, 4.0), (9.0, 18.0)]);
        assert!(c.leaves_out());
        assert_eq!(c.length(), 13.0);
        // Down to one, it stays.
        assert!(c.flip(0));
        assert!(!c.flip(2));
        assert_eq!(c.kept(), [(9.0, 18.0)]);
        assert!(!c.flip(9));
    }

    #[test]
    fn undo_goes_back_one_change_at_a_time() {
        let mut c = Cuts::new(10.0);
        c.cut(5.0);
        c.flip(0);
        assert!(c.undo());
        assert_eq!(c.kept(), [(0.0, 10.0)]);
        assert_eq!(c.pieces().len(), 2);
        assert!(c.redo() && c.kept() == [(5.0, 10.0)] && !c.redo());
        assert!(c.undo() && c.undo());
        assert_eq!(c.pieces(), Cuts::new(10.0).pieces());
        assert!(!c.undo());
        // Something new closes the way forward.
        assert!(c.redo() && c.undo() && c.cut(2.0) && !c.redo());
    }

    #[test]
    fn a_moment_is_in_one_piece() {
        let mut c = Cuts::new(10.0);
        c.cut(5.0);
        assert_eq!(c.piece_at(0.0), 0);
        assert_eq!(c.piece_at(4.99), 0);
        assert_eq!(c.piece_at(5.0), 1);
        assert_eq!(c.piece_at(99.0), 1);
    }
}
