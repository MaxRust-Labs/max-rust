use unicode_width::UnicodeWidthStr;

/// Unicode-safe single/multi-line text editor with byte-aligned cursor tracking.
#[derive(Debug, Clone, Default)]
pub struct TextInput {
    text: String,
    /// Cursor position in UTF-8 bytes (always on a `char` boundary).
    cursor: usize,
}

impl TextInput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
    }

    pub fn set_text(&mut self, value: impl Into<String>) {
        self.text = value.into();
        self.cursor = self.text.len();
    }

    pub fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }

    pub fn insert_char(&mut self, ch: char) {
        self.text.insert(self.cursor, ch);
        self.cursor += ch.len_utf8();
    }

    pub fn insert_newline(&mut self) {
        self.insert_char('\n');
    }

    pub fn backspace(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        let prev = self.prev_char_boundary(self.cursor);
        self.text.drain(prev..self.cursor);
        self.cursor = prev;
        true
    }

    pub fn delete(&mut self) -> bool {
        if self.cursor >= self.text.len() {
            return false;
        }
        let next = self.next_char_boundary(self.cursor);
        self.text.drain(self.cursor..next);
        true
    }

    pub fn move_left(&mut self) {
        if self.cursor > 0 {
            self.cursor = self.prev_char_boundary(self.cursor);
        }
    }

    pub fn move_right(&mut self) {
        if self.cursor < self.text.len() {
            self.cursor = self.next_char_boundary(self.cursor);
        }
    }

    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.text.len();
    }

    pub fn line_count(&self) -> usize {
        self.text.split('\n').count().max(1)
    }

    /// Returns `(line_index, display_column_width)` of the cursor for terminal placement.
    pub fn cursor_line_col(&self) -> (usize, usize) {
        let before = &self.text[..self.cursor];
        let mut line_idx = 0usize;
        let mut last_line_start = 0usize;
        for (i, ch) in before.char_indices() {
            if ch == '\n' {
                line_idx += 1;
                last_line_start = i + 1;
            }
        }
        let col = UnicodeWidthStr::width(&before[last_line_start..]);
        (line_idx, col)
    }

    fn prev_char_boundary(&self, idx: usize) -> usize {
        let mut i = idx.saturating_sub(1);
        while i > 0 && !self.text.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    fn next_char_boundary(&self, idx: usize) -> usize {
        let mut i = idx + 1;
        while i < self.text.len() && !self.text.is_char_boundary(i) {
            i += 1;
        }
        i.min(self.text.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cyrillic_editing_and_cursor_movement() {
        let mut input = TextInput::new();
        for ch in "Привет мир".chars() {
            input.insert_char(ch);
        }
        assert_eq!(input.as_str(), "Привет мир");
        assert_eq!(input.cursor_line_col(), (0, 10));

        // Move left 4 chars (" мир") and insert comma
        for _ in 0..4 {
            input.move_left();
        }
        input.insert_char(',');
        assert_eq!(input.as_str(), "Привет, мир");
        assert_eq!(input.cursor_line_col(), (0, 7));

        // Backspace removes comma
        assert!(input.backspace());
        assert_eq!(input.as_str(), "Привет мир");

        // Delete removes space
        assert!(input.delete());
        assert_eq!(input.as_str(), "Приветмир");

        // Home and End
        input.move_home();
        assert_eq!(input.cursor_line_col(), (0, 0));
        input.insert_char('«');
        input.move_end();
        input.insert_char('»');
        assert_eq!(input.as_str(), "«Приветмир»");
    }

    #[test]
    fn multiline_cursor_coordinates() {
        let mut input = TextInput::new();
        input.set_text("Строка 1\nВторая");
        assert_eq!(input.line_count(), 2);
        assert_eq!(input.cursor_line_col(), (1, 6));

        input.move_left();
        input.move_left();
        assert_eq!(input.cursor_line_col(), (1, 4));
    }
}
