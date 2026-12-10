//! A minimal text field: one line, or several when `multiline`.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Debug, Clone)]
pub struct TextArea {
    lines: Vec<Vec<char>>,
    row: usize,
    col: usize,
    multiline: bool,
}

impl TextArea {
    pub fn new(text: &str, multiline: bool) -> TextArea {
        let mut lines: Vec<Vec<char>> = if multiline {
            text.split('\n').map(|l| l.chars().collect()).collect()
        } else {
            vec![text.replace('\n', " ").chars().collect()]
        };
        if lines.is_empty() {
            lines.push(Vec::new());
        }
        let row = lines.len() - 1;
        let col = lines[row].len();
        TextArea {
            lines,
            row,
            col,
            multiline,
        }
    }

    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|l| l.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn lines(&self) -> Vec<String> {
        self.lines.iter().map(|l| l.iter().collect()).collect()
    }

    /// Cursor as (line, column in chars).
    pub fn cursor(&self) -> (usize, usize) {
        (self.row, self.col)
    }

    /// Handles an editing key. Returns false for keys it does not use.
    pub fn input(&mut self, key: KeyEvent) -> bool {
        let line_len = self.lines[self.row].len();
        match key.code {
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.lines[self.row].insert(self.col, c);
                self.col += 1;
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.lines[self.row].drain(..self.col);
                self.col = 0;
            }
            KeyCode::Enter if self.multiline => {
                let rest = self.lines[self.row].split_off(self.col);
                self.lines.insert(self.row + 1, rest);
                self.row += 1;
                self.col = 0;
            }
            KeyCode::Backspace => {
                if self.col > 0 {
                    self.col -= 1;
                    self.lines[self.row].remove(self.col);
                } else if self.row > 0 {
                    let line = self.lines.remove(self.row);
                    self.row -= 1;
                    self.col = self.lines[self.row].len();
                    self.lines[self.row].extend(line);
                }
            }
            KeyCode::Delete => {
                if self.col < line_len {
                    self.lines[self.row].remove(self.col);
                } else if self.row + 1 < self.lines.len() {
                    let next = self.lines.remove(self.row + 1);
                    self.lines[self.row].extend(next);
                }
            }
            KeyCode::Left => {
                if self.col > 0 {
                    self.col -= 1;
                } else if self.row > 0 {
                    self.row -= 1;
                    self.col = self.lines[self.row].len();
                }
            }
            KeyCode::Right => {
                if self.col < line_len {
                    self.col += 1;
                } else if self.row + 1 < self.lines.len() {
                    self.row += 1;
                    self.col = 0;
                }
            }
            KeyCode::Up if self.row > 0 => {
                self.row -= 1;
                self.col = self.col.min(self.lines[self.row].len());
            }
            KeyCode::Down if self.row + 1 < self.lines.len() => {
                self.row += 1;
                self.col = self.col.min(self.lines[self.row].len());
            }
            KeyCode::Home => self.col = 0,
            KeyCode::End => self.col = line_len,
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn edits_lines() {
        let mut t = TextArea::new("ab", true);
        t.input(key(KeyCode::Left));
        t.input(key(KeyCode::Enter));
        t.input(key(KeyCode::Char('x')));
        assert_eq!(t.text(), "a\nxb");
        t.input(key(KeyCode::Home));
        t.input(key(KeyCode::Backspace));
        assert_eq!(t.text(), "axb");
        assert_eq!(t.cursor(), (0, 1));
    }

    #[test]
    fn single_line_ignores_enter() {
        let mut t = TextArea::new("a\nb", false);
        assert_eq!(t.text(), "a b");
        assert!(!t.input(key(KeyCode::Enter)));
    }
}
