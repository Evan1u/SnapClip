//! Minimal multi-line text buffer with caret and selection.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextEdit {
    chars: Vec<char>,
    pub caret: usize,
    pub anchor: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

impl TextEdit {
    pub fn new(text: &str) -> Self {
        let chars: Vec<char> = text.chars().collect();
        let n = chars.len();
        TextEdit { chars, caret: n, anchor: n }
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn len(&self) -> usize {
        self.chars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn range(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn selected(&self) -> String {
        let (a, b) = self.range();
        self.chars[a..b].iter().collect()
    }

    pub fn insert(&mut self, s: &str) {
        let (a, b) = self.range();
        let new: Vec<char> = s
            .replace("\r\n", "\n")
            .chars()
            .map(|c| if c == '\r' { '\n' } else { c })
            .filter(|c| *c == '\n' || !c.is_control())
            .collect();
        self.caret = a + new.len();
        self.anchor = self.caret;
        self.chars.splice(a..b, new);
    }

    pub fn backspace(&mut self) {
        if self.caret == self.anchor {
            self.anchor = self.caret.saturating_sub(1);
        }
        self.insert("");
    }

    pub fn delete(&mut self) {
        if self.caret == self.anchor {
            self.anchor = (self.caret + 1).min(self.len());
        }
        self.insert("");
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.len();
    }

    pub fn set_caret(&mut self, i: usize, extend: bool) {
        self.caret = i.min(self.len());
        if !extend {
            self.anchor = self.caret;
        }
    }

    /// (line, column) of a character index.
    pub fn line_col(&self, i: usize) -> (usize, usize) {
        let before = &self.chars[..i];
        let line = before.iter().filter(|c| **c == '\n').count();
        let col = before.iter().rev().take_while(|c| **c != '\n').count();
        (line, col)
    }

    pub fn index_at(&self, line: usize, col: usize) -> usize {
        let mut start = 0;
        for (n, l) in self.chars.split(|c| *c == '\n').enumerate() {
            if n == line {
                return start + col.min(l.len());
            }
            start += l.len() + 1;
        }
        self.len()
    }

    pub fn lines(&self) -> Vec<String> {
        self.chars.split(|c| *c == '\n').map(|l| l.iter().collect()).collect()
    }

    pub fn motion(&mut self, m: Motion, extend: bool) {
        let (a, b) = self.range();
        let (line, col) = self.line_col(self.caret);
        let to = match m {
            Motion::Left if a != b && !extend => a,
            Motion::Right if a != b && !extend => b,
            Motion::Left => self.caret.saturating_sub(1),
            Motion::Right => self.caret + 1,
            Motion::Up if line == 0 => 0,
            Motion::Up => self.index_at(line - 1, col),
            Motion::Down => self.index_at(line + 1, col),
            Motion::Home => self.caret - col,
            Motion::End => self.index_at(line, usize::MAX),
        };
        self.set_caret(to, extend);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_and_deleting() {
        let mut t = TextEdit::new("");
        t.insert("你好\r\nab\u{8}");
        assert_eq!(t.text(), "你好\nab");
        t.backspace();
        t.motion(Motion::Up, false);
        assert_eq!(t.caret, 1);
        t.delete();
        assert_eq!(t.text(), "你\na");
        t.select_all();
        t.insert("x");
        assert_eq!((t.text().as_str(), t.caret, t.anchor), ("x", 1, 1));
        t.backspace();
        t.backspace();
        t.delete();
        assert!(t.is_empty());
    }

    #[test]
    fn motions_and_selection() {
        let mut t = TextEdit::new("abc\nde");
        t.motion(Motion::Home, true);
        assert_eq!(t.selected(), "de");
        t.motion(Motion::Left, false);
        assert_eq!(t.caret, 4);
        t.motion(Motion::Left, false);
        assert_eq!(t.line_col(t.caret), (0, 3));
        t.motion(Motion::Down, false);
        assert_eq!(t.line_col(t.caret), (1, 2));
        t.motion(Motion::Down, false);
        assert_eq!(t.caret, 6);
        t.motion(Motion::Right, false);
        assert_eq!(t.caret, 6);
    }
}
