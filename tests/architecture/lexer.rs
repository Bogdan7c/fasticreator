//! Разбор исходника Rust в дерево лексем: комментарии и содержимое строк отброшены, скобки сгруппированы.
//! Проверкам архитектуры этого хватает, а компилятор и внешний разборщик им не нужны: те же файлы собирает
//! и тест корневого пакета, и `xtask`, которому нельзя тянуть тяжёлые зависимости.

use anyhow::{Result, bail};

/// Лексема или группа в скобках. `line` — строка начала, с единицы.
#[derive(Debug, Clone)]
pub enum Tree {
    Ident {
        name: String,
        line: u32,
    },
    /// Знак препинания; `::` и `=>` идут одной лексемой.
    Punct {
        text: &'static str,
    },
    /// Содержимое строкового литерала как в коде, без раскрытия `\`.
    Text {
        value: String,
    },
    /// Числа и символы: проверкам важно только то, что здесь не имя.
    Literal,
    Group {
        open: char,
        trees: Vec<Tree>,
    },
}

impl Tree {
    pub fn ident(&self) -> Option<&str> {
        match self {
            Self::Ident { name, .. } => Some(name),
            _ => None,
        }
    }

    pub fn is_ident(&self, expected: &str) -> bool {
        self.ident() == Some(expected)
    }

    pub fn is_punct(&self, expected: &str) -> bool {
        matches!(self, Self::Punct { text, .. } if *text == expected)
    }

    pub fn group(&self, expected: char) -> Option<&[Tree]> {
        match self {
            Self::Group { open, trees } if *open == expected => Some(trees),
            _ => None,
        }
    }
}

const PUNCTS: &[&str] = &[
    "::", "=>", "#", "!", "$", "%", "&", "*", "+", ",", "-", ".", "/", ":", ";", "<", "=", ">",
    "?", "@", "^", "|", "~",
];

/// Разбирает весь файл. Несошедшиеся скобки и незакрытые строки — ошибка: молча потерянный кусок файла
/// означал бы молча пропущенную проверку.
pub fn lex(source: &str) -> Result<Vec<Tree>> {
    let mut lexer = Lexer {
        chars: source.chars().collect(),
        at: 0,
        line: 1,
    };
    let trees = lexer.trees(None)?;
    Ok(trees)
}

struct Lexer {
    chars: Vec<char>,
    at: usize,
    line: u32,
}

impl Lexer {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let next = self.peek(0)?;
        self.at += 1;
        if next == '\n' {
            self.line += 1;
        }
        Some(next)
    }

    fn trees(&mut self, closing: Option<char>) -> Result<Vec<Tree>> {
        let mut trees = Vec::new();
        while let Some(next) = self.peek(0) {
            let line = self.line;
            match next {
                _ if next.is_whitespace() => {
                    self.bump();
                }
                '/' if self.peek(1) == Some('/') => self.line_comment(),
                '/' if self.peek(1) == Some('*') => self.block_comment()?,
                '(' | '[' | '{' => {
                    self.bump();
                    let closing = match next {
                        '(' => ')',
                        '[' => ']',
                        _ => '}',
                    };
                    trees.push(Tree::Group {
                        open: next,
                        trees: self.trees(Some(closing))?,
                    });
                }
                ')' | ']' | '}' => {
                    if closing != Some(next) {
                        bail!("лишняя скобка `{next}` в строке {line}");
                    }
                    self.bump();
                    return Ok(trees);
                }
                '"' => trees.push(Tree::Text {
                    value: self.quoted()?,
                }),
                '\'' => {
                    if let Some(literal) = self.char_or_lifetime()? {
                        trees.push(literal);
                    }
                }
                _ if next.is_ascii_digit() => {
                    self.number();
                    trees.push(Tree::Literal);
                }
                _ if is_word(next) => trees.push(self.word(line)?),
                _ => trees.push(self.punct()?),
            }
        }
        match closing {
            Some(expected) => bail!("не закрыта скобка: ждали `{expected}`"),
            None => Ok(trees),
        }
    }

    fn line_comment(&mut self) {
        while self.peek(0).is_some_and(|next| next != '\n') {
            self.bump();
        }
    }

    fn block_comment(&mut self) -> Result<()> {
        let started = self.line;
        let mut depth = 0_usize;
        loop {
            match (self.peek(0), self.peek(1)) {
                (Some('/'), Some('*')) => {
                    depth += 1;
                    self.bump();
                    self.bump();
                }
                (Some('*'), Some('/')) => {
                    depth -= 1;
                    self.bump();
                    self.bump();
                    if depth == 0 {
                        return Ok(());
                    }
                }
                (Some(_), _) => {
                    self.bump();
                }
                (None, _) => bail!("не закрыт комментарий из строки {started}"),
            }
        }
    }

    fn quoted(&mut self) -> Result<String> {
        let started = self.line;
        self.bump();
        let mut value = String::new();
        while let Some(next) = self.bump() {
            match next {
                '"' => return Ok(value),
                '\\' => {
                    value.push(next);
                    value.extend(self.bump());
                }
                _ => value.push(next),
            }
        }
        bail!("не закрыта строка из строки {started}")
    }

    /// `r"..."`, `r#"..."#`: решётки уже на месте, первая — под курсором.
    fn raw(&mut self) -> Result<String> {
        let started = self.line;
        let mut hashes = 0;
        while self.peek(0) == Some('#') {
            hashes += 1;
            self.bump();
        }
        self.bump();
        let mut value = String::new();
        while let Some(next) = self.bump() {
            if next == '"' && (0..hashes).all(|ahead| self.peek(ahead) == Some('#')) {
                self.at += hashes;
                return Ok(value);
            }
            value.push(next);
        }
        bail!("не закрыта сырая строка из строки {started}")
    }

    fn char_or_lifetime(&mut self) -> Result<Option<Tree>> {
        let started = self.line;
        let is_char = self.peek(1) == Some('\\') || self.peek(2) == Some('\'');
        self.bump();
        if !is_char {
            // Время жизни: апостроф отброшен, имя разберётся следующим шагом и никому не мешает.
            while self.peek(0).is_some_and(is_word) {
                self.bump();
            }
            return Ok(None);
        }
        while let Some(next) = self.bump() {
            match next {
                '\'' => return Ok(Some(Tree::Literal)),
                '\\' => {
                    self.bump();
                }
                _ => {}
            }
        }
        bail!("не закрыт символ из строки {started}")
    }

    fn number(&mut self) {
        while let Some(next) = self.peek(0) {
            let fraction = next == '.' && self.peek(1).is_some_and(|after| after.is_ascii_digit());
            if !(is_word(next) || fraction) {
                break;
            }
            self.bump();
        }
    }

    /// Имя, либо приставка строки: `b"`, `c"`, `r"`, `br#"`, `cr#"`, `b'`, либо сырое имя `r#type`.
    fn word(&mut self, line: u32) -> Result<Tree> {
        let mut name = String::new();
        while let Some(next) = self.peek(0).filter(|next| is_word(*next)) {
            name.push(next);
            self.bump();
        }
        let raw_prefix = matches!(name.as_str(), "r" | "br" | "cr");
        match self.peek(0) {
            Some('"') if raw_prefix => Ok(Tree::Text { value: self.raw()? }),
            Some('"') if matches!(name.as_str(), "b" | "c") => Ok(Tree::Text {
                value: self.quoted()?,
            }),
            Some('#') if raw_prefix && matches!(self.peek(1), Some('"' | '#')) => {
                Ok(Tree::Text { value: self.raw()? })
            }
            Some('#') if name == "r" && self.peek(1).is_some_and(is_word) => {
                self.bump();
                self.word(line)
            }
            Some('\'') if name == "b" => Ok(self.char_or_lifetime()?.unwrap_or(Tree::Literal)),
            _ => Ok(Tree::Ident { name, line }),
        }
    }

    fn punct(&mut self) -> Result<Tree> {
        let found = PUNCTS.iter().copied().find(|punct| {
            punct
                .chars()
                .enumerate()
                .all(|(ahead, expected)| self.peek(ahead) == Some(expected))
        });
        let Some(text) = found else {
            bail!("неизвестный знак {:?} в строке {}", self.peek(0), self.line);
        };
        for _ in text.chars() {
            self.bump();
        }
        Ok(Tree::Punct { text })
    }
}

fn is_word(next: char) -> bool {
    next == '_' || next.is_alphanumeric()
}
