use super::*;

fn told(sheet: &Sheet) -> String {
    let rows = std::iter::once(sheet.columns()).chain(sheet.rows().iter().map(Vec::as_slice));
    rows.map(|row| row.join("|")).collect::<Vec<_>>().join("/")
}

#[test]
fn the_delimiter_is_seen_in_the_text() {
    for text in [
        "City,People\nKyiv,2950000\n",
        "City;People\r\nKyiv;2950000\r\n",
        "City\tPeople\nKyiv\t2950000",
        "sep=;\nCity;People\nKyiv;2950000",
        "\u{feff}City,People\n\n,\nKyiv, 2950000 \n",
    ] {
        assert_eq!(
            told(&read_cells(text).unwrap().sheet),
            "City|People/Kyiv|2950000",
            "{text:?}"
        );
    }
}

/// Запятые в дробях и в тексте разделителем не становятся.
#[test]
fn commas_inside_cells_stay_inside() {
    let sheet = read_cells("Name;Share\nTea, black;12,5\nCoffee;7,25")
        .unwrap()
        .sheet;
    assert_eq!(told(&sheet), "Name|Share/Tea, black|12,5/Coffee|7,25");
    let sheet = read_cells("Name,Note\nTea,\"hot, \"\"fresh\"\"\nnew line\"")
        .unwrap()
        .sheet;
    assert_eq!(sheet.cell(0, 1), "hot, \"fresh\"\nnew line");
}

#[test]
fn a_file_is_read_in_its_own_encoding() {
    let text = "Город;Люди\nКиев;2950000\nОдесса;1010000\n";
    let (old, _, _) = encoding_rs::WINDOWS_1251.encode(text);
    let wide: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    for bytes in [text.as_bytes(), old.as_ref(), wide.as_slice()] {
        let sheet = read_file(bytes).unwrap().sheet;
        assert_eq!(told(&sheet), "Город|Люди/Киев|2950000/Одесса|1010000");
    }
}

#[test]
fn what_is_not_a_table_is_refused() {
    assert_eq!(read_file(b"PK\x03\x04\x00\x00"), Err(ReadError::NotText));
    assert_eq!(read_file(b""), Err(ReadError::Empty));
    assert_eq!(read_cells("\n \n"), Err(ReadError::Empty));
    // Одна колонка — тоже таблица.
    assert_eq!(
        told(&read_cells("Name\nAnna\nOleg").unwrap().sheet),
        "Name/Anna/Oleg"
    );
}

fn odd(text: &str) -> (String, Vec<Oddity>) {
    let read = read_cells(text).unwrap();
    (told(&read.sheet), read.oddities)
}

#[test]
fn a_good_table_has_nothing_odd() {
    for text in [
        "City,People\nKyiv,2950000\nLviv,717000",
        "Country;2024;2025;2026\nUA;1;2;3\nPL;4;5;6",
        "Name\t1\t2\t3\nAnna\t5\t4\t5",
        "Year,Sold\n2024,5\n2025,7",
        "Note,Size\n\"a \"\"b\"\"\",5\" pipe",
        // Пустые хвосты строк часть программ не дописывает, но здесь они на месте.
        "City,Photo\nKyiv,\nLviv,",
    ] {
        assert_eq!(odd(text).1, [], "{text}");
    }
}

/// Кавычка без пары не прячет строки, которые идут за ней.
#[test]
fn an_unclosed_quote_does_not_swallow_the_rest() {
    let (sheet, oddities) = odd("City,Note\nKyiv,\"big\nLviv,old\nOdesa,sea");
    assert_eq!(sheet, "City|Note/Kyiv|\"big/Lviv|old/Odesa|sea");
    assert_eq!(oddities, [Oddity::UnclosedQuote]);
}

/// «2,950,000» без кавычек рассыпается на три ячейки, и число в колонке уже не то.
#[test]
fn a_row_with_extra_cells_is_named() {
    let (_, oddities) = odd("City,People\nKyiv,2,950,000\nLviv,717000\nOdesa,1010000\nUman");
    assert_eq!(oddities, [Oddity::UnevenRows(vec![0, 3])]);
    let words = oddities[0].to_string();
    assert!(words.starts_with("Rows 1, 4:"), "{words}");
}

#[test]
fn a_first_row_of_data_is_not_lost() {
    let (sheet, oddities) = odd("Kyiv,2950000\nLviv,717000\nOdesa,1010000");
    assert_eq!(
        sheet,
        "Column 1|Column 2/Kyiv|2950000/Lviv|717000/Odesa|1010000"
    );
    assert_eq!(oddities, [Oddity::NoNames]);
    // Номера строк считаются уже вместе с ней.
    let (_, oddities) = odd("Kyiv,2950000\nLviv,717000,5\nOdesa,1010000");
    assert_eq!(oddities, [Oddity::NoNames, Oddity::UnevenRows(vec![1])]);
}

#[test]
fn spreadsheet_errors_are_seen() {
    let (_, oddities) = odd("City,People\nKyiv,#REF!\nLviv,5\nOdesa,#n/a\nDnipro,####");
    assert_eq!(oddities, [Oddity::Errors(vec![0, 2, 3])]);
    assert!(!is_error("#ff7a3d") && !is_error("#1 in the list") && !is_error("#"));
}

/// Не поместившееся не пропадает молча.
#[test]
fn what_did_not_fit_is_counted() {
    let tall = format!("A,B\n{}", "1,2\n".repeat(150_000));
    let read = read_cells(&tall).unwrap();
    let (kept, all) = (100_000, 150_000);
    assert_eq!(read.sheet.rows().len(), kept);
    assert_eq!(read.oddities, [Oddity::RowsCut { kept, all }]);
    let wide = format!("{}\n{}", "n,".repeat(400), "x,".repeat(400));
    let read = read_cells(&wide).unwrap();
    assert_eq!(read.sheet.columns().len(), MOST_COLUMNS);
    let (kept, all) = (MOST_COLUMNS, 401);
    assert_eq!(read.oddities, [Oddity::ColumnsCut { kept, all }]);
    let long = format!("A,B\n{},2", "щ".repeat(50_000));
    let read = read_cells(&long).unwrap();
    assert!(read.sheet.cell(0, 0).chars().count() < 5_000);
    assert_eq!(read.oddities, [Oddity::CellsCut(1)]);
}

#[test]
fn foreign_files_are_refused_with_a_reason() {
    let page = b"<!DOCTYPE html><html><body>Sign in</body></html>";
    assert_eq!(read_file(page), Err(ReadError::WebPage));
    let noise: Vec<u8> = (0..4000_u32).map(|at| (at * 7 % 31 + 1) as u8).collect();
    assert_eq!(read_file(&noise), Err(ReadError::NotText));
    // Невидимые знаки в ячейке отбрасываются, а сама она остаётся.
    let text = format!(
        "City,Note\nKyiv,big\u{1b}[31m city{}",
        " and old".repeat(30)
    );
    let sheet = read_file(text.as_bytes()).unwrap().sheet;
    assert!(sheet.cell(0, 1).starts_with("big[31m city"));
}

/// Что бы ни случилось с файлом, чтение кончается и таблица остаётся прямоугольной.
#[test]
fn a_spoiled_file_never_breaks_the_reader() {
    let good =
        "sep=;\nCity;People;Share\nKyiv;\"2 950 000\";12,5\nОдеса;1.4M;#N/A\r\n\"a\nb\";(300);-7\n";
    let mut seed = 1_u64;
    let mut roll = |sides: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % sides
    };
    let spice = b"\";,\t\n\r\0\xff\xd0#.- 9";
    for _ in 0..4_000 {
        let mut bytes = good.as_bytes().to_vec();
        for _ in 0..roll(8) + 1 {
            let at = roll(bytes.len());
            match roll(4) {
                0 => bytes.truncate(at.max(1)),
                1 => bytes.insert(at, spice[roll(spice.len())]),
                2 => {
                    bytes.remove(at);
                }
                _ => bytes[at] = spice[roll(spice.len())],
            }
            if bytes.is_empty() {
                bytes.push(b',');
            }
        }
        let Ok(read) = read_file(&bytes) else {
            continue;
        };
        let sheet = &read.sheet;
        let width = sheet.columns().len();
        assert!(sheet.rows().iter().all(|row| row.len() == width));
        for (index, name) in sheet.columns().iter().enumerate() {
            assert_eq!(sheet.column(name), Some(index), "имена не повторяются");
            let reader = crate::NumberReader::of(sheet.cells_of(index));
            let values = sheet.cells_of(index).filter_map(|cell| reader.read(cell));
            assert!(values.sum::<f64>().is_finite());
        }
        // Прочитанное ещё раз — то же самое: проект откроется таким же.
        let again = Sheet::new(sheet.columns().to_vec(), sheet.rows().to_vec());
        assert_eq!(&again, sheet);
    }
}

/// Excel на русской и украинской Windows: точка с запятой, дробная запятая, неразрывные пробелы и CP1251.
#[test]
fn a_file_of_eastern_excel_is_read_as_written() {
    let text = "Город;Население;Доля\r\nКиев;2\u{a0}950\u{a0}000;12,5\r\nЛьвов;717\u{a0}000;1\u{a0}234,56\r\n";
    let (old, _, is_lossy) = encoding_rs::WINDOWS_1251.encode(text);
    assert!(!is_lossy);
    // Файл бывает и совсем коротким, и почти без букв: кодировку всё равно надо узнать.
    let short = encoding_rs::WINDOWS_1251
        .encode("Имя;Цена\r\nЧай;1\u{a0}234,56")
        .0
        .into_owned();
    let digits = encoding_rs::WINDOWS_1251
        .encode("A;B\r\nx;1\u{a0}234,56")
        .0
        .into_owned();
    for (bytes, names, row, value) in [
        (
            old.into_owned(),
            vec!["Город", "Население", "Доля"],
            1,
            1_234.56,
        ),
        (
            text.as_bytes().to_vec(),
            vec!["Город", "Население", "Доля"],
            1,
            1_234.56,
        ),
        (short, vec!["Имя", "Цена"], 0, 1_234.56),
        (digits, vec!["A", "B"], 0, 1_234.56),
    ] {
        let read = read_file(&bytes).unwrap();
        assert_eq!(read.sheet.columns(), names);
        assert_eq!(read.oddities, []);
        let last = names.len() - 1;
        let reader = crate::NumberReader::of(read.sheet.cells_of(last));
        assert_eq!(reader.read(read.sheet.cell(row, last)), Some(value));
    }
}
