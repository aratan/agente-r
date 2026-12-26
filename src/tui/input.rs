//! Buffer de edición de la línea de entrada del TUI: texto + cursor.
//!
//! Funciones puras, sin E/S: el hilo principal las usa al procesar teclas.

/// Buffer de edición de una línea: texto + posición del cursor.
#[derive(Debug, Clone)]
pub struct Input {
    chars: Vec<char>,
    cursor: usize,
}

impl Default for Input {
    fn default() -> Self {
        Self::new()
    }
}

impl Input {
    pub fn new() -> Self {
        Self {
            chars: Vec::new(),
            cursor: 0,
        }
    }

    /// Inserta un carácter imprimible en la posición del cursor.
    pub fn insert(&mut self, ch: char) {
        self.chars.insert(self.cursor, ch);
        self.cursor += 1;
    }

    /// Borra el carácter a la izquierda del cursor (Backspace).
    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.chars.remove(self.cursor);
        }
    }

    /// Borra el carácter bajo el cursor (Delete).
    pub fn delete(&mut self) {
        if self.cursor < self.chars.len() {
            self.chars.remove(self.cursor);
        }
    }

    /// Borra hacia atrás hasta el límite de la palabra anterior (Ctrl+W).
    /// Los espacios entre la palabra y el cursor se consumen con ella; los
    /// que preceden a la palabra se quedan.
    pub fn delete_word(&mut self) {
        let from = self.cursor;
        let mut end = from;
        while end > 0 && self.chars[end - 1].is_whitespace() {
            end -= 1;
        }
        let mut start = end;
        while start > 0 && !self.chars[start - 1].is_whitespace() {
            start -= 1;
        }
        self.cursor = start;
        self.chars.drain(start..from);
    }

    /// Limpia toda la línea (Ctrl+U).
    pub fn clear(&mut self) {
        self.chars.clear();
        self.cursor = 0;
    }

    pub fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn move_right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.chars.len());
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.chars.len();
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.chars.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserta_en_el_cursor_sin_destruir_lo_escrito() {
        let mut input = Input::new();
        for ch in "hola".chars() {
            input.insert(ch);
        }
        assert_eq!(input.text(), "hola");
        // Cursor tras la última letra: una tecla más va al final.
        input.insert('!');
        assert_eq!(input.text(), "hola!");
        // Retrocede y escribe en medio: la cursor manda, no el final.
        input.home();
        input.move_right();
        input.insert('X');
        assert_eq!(input.text(), "hXola!");
    }

    #[test]
    fn backspace_y_delete_respetan_el_cursor() {
        let mut input = Input::new();
        for ch in "abcf".chars() {
            input.insert(ch);
        }
        input.backspace();
        assert_eq!(input.text(), "abc");
        input.move_right();
        input.delete();
        assert_eq!(input.text(), "abc");
        // En los bordes no paniquea ni se salga del rango.
        input.home();
        input.backspace();
        input.move_left();
        assert_eq!(input.cursor(), 0);
        input.delete();
        assert_eq!(input.text(), "bc");
        input.end();
        input.delete();
        assert_eq!(input.text(), "bc");
    }

    #[test]
    fn ctrl_borra_palabras_atras() {
        let mut input = Input::new();
        for ch in "hola mundo".chars() {
            input.insert(ch);
        }
        input.delete_word();
        assert_eq!(input.text(), "hola ");
        // Doble palabra: se salta el espacio intermedia.
        input.delete_word();
        assert_eq!(input.text(), "");
        // Con solo espacios atrás también se consume.
        let mut input = Input::new();
        input.insert(' ');
        input.delete_word();
        assert_eq!(input.text(), "");
    }

    #[test]
    fn ctrl_u_limpa_y_el_cursor_queda_en_cero() {
        let mut input = Input::new();
        for ch in "algo largo".chars() {
            input.insert(ch);
        }
        input.clear();
        assert!(input.is_empty());
        assert_eq!(input.cursor(), 0);
        assert_eq!(input.text(), "");
    }

    #[test]
    fn el_cursor_nunca_sale_del_buffer() {
        let mut input = Input::new();
        input.insert('a');
        input.move_left();
        assert_eq!(input.cursor(), 0);
        input.move_right();
        input.move_right();
        input.end();
        assert_eq!(input.cursor(), 1);
        input.home();
        input.move_right();
        input.move_right();
        assert_eq!(input.cursor(), 1);
    }
}
