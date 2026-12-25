//! Имена деталей. Программы пишут их в файл не всегда, а правкам нужен хозяин, поэтому имя есть у
//! каждой детали и повторяться не может.
use std::collections::HashMap;

/// Как зовётся деталь, у которой в файле нет ни своего имени, ни имени группы.
const NAMELESS: &str = "Part";

#[derive(Default)]
pub(crate) struct Names {
    used: HashMap<String, usize>,
}

impl Names {
    /// Второй «Hill» становится «Hill 2». Номер зависит только от порядка в файле: после обновления
    /// та же деталь зовётся так же.
    pub(crate) fn unique(&mut self, wanted: &str) -> String {
        let base = match wanted.trim() {
            "" => NAMELESS,
            named => named,
        };
        loop {
            let count = self.used.entry(base.to_owned()).or_default();
            *count += 1;
            let name = match *count {
                1 => base.to_owned(),
                count => format!("{base} {count}"),
            };
            // «Hill 2» могли назвать и сами авторы файла.
            if name == base || !self.used.contains_key(&name) {
                self.used.entry(name.clone()).or_insert(1);
                return name;
            }
        }
    }
}

/// Имя из файла по-человечески. Illustrator прячет в нём пробелы и знаки за кодами вида `_x20_`.
pub(crate) fn readable(id: &str) -> String {
    let mut name = String::with_capacity(id.len());
    let mut rest = id;
    while let Some(start) = rest.find("_x") {
        name.push_str(&rest[..start]);
        let code = &rest[start + 2..];
        let decoded = code.find('_').and_then(|end| {
            let digits = code.get(..end).filter(|_| (2..=4).contains(&end))?;
            let letter = char::from_u32(u32::from_str_radix(digits, 16).ok()?)?;
            Some((letter, &code[end + 1..]))
        });
        match decoded {
            Some((letter, after)) => {
                name.push(letter);
                rest = after;
            }
            None => {
                name.push_str("_x");
                rest = code;
            }
        }
    }
    name.push_str(rest);
    name
}
