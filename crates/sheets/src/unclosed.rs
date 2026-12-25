//! Незакрытая кавычка. Сам разбор CSV о ней молчит: остаток файла просто становится одной ячейкой.

/// Кончился ли текст внутри кавычек. Кавычка открывает ячейку, только если стоит в самом её начале.
pub(crate) fn has_open_quote(text: &str, delimiter: u8) -> bool {
    #[derive(PartialEq)]
    enum At {
        CellStart,
        Inside,
        /// Сразу после кавычки внутри ячейки: закрывает она её или это «""».
        AfterQuote,
        Plain,
    }
    let mut at = At::CellStart;
    for byte in text.bytes() {
        let is_edge = byte == delimiter || byte == b'\n' || byte == b'\r';
        at = match (at, byte) {
            (At::CellStart, b'"') | (At::AfterQuote, b'"') => At::Inside,
            // Пробелы перед кавычкой отрезаются вместе с ней.
            (At::CellStart, b' ') => At::CellStart,
            (At::Inside, b'"') => At::AfterQuote,
            (At::Inside, _) => At::Inside,
            _ if is_edge => At::CellStart,
            _ => At::Plain,
        };
    }
    at == At::Inside
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_quote_that_opens_a_cell_counts() {
        for text in [
            "a,\"b\"",
            "a,\"b, \"\"c\"\"\"\n",
            "5\" pipe,x",
            "\"a\nb\",c",
            "",
        ] {
            assert!(!has_open_quote(text, b','), "{text:?}");
        }
        for text in ["a,\"b\nc,d\n", "\"", "a,\"b\"\""] {
            assert!(has_open_quote(text, b','), "{text:?}");
        }
    }
}
