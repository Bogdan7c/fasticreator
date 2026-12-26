use super::*;
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::SimpleFileOptions};

const LIMITS: Limits = Limits {
    attachments: 1 << 20,
};
const PICTURE: &[u8] = b"picture bytes";
const FONT: &[u8] = b"font bytes";

fn attached(content: &[u8], extension: &str) -> AttachedFile {
    AttachedFile::new(print_of(content).unwrap(), extension)
}

fn manifest() -> Manifest {
    let mut manifest = Manifest::new("0a".into(), "0b".into());
    manifest.media.push(attached(PICTURE, "PNG"));
    manifest.fonts.push(AttachedFont {
        family: "Mono".into(),
        files: vec![attached(FONT, "ttf")],
    });
    manifest
}

fn packed(picture: &'static [u8]) -> Vec<u8> {
    let attachments = [
        (Folder::Media, attached(PICTURE, "PNG"), picture),
        (Folder::Fonts, attached(FONT, "ttf"), FONT),
    ];
    let attachments = attachments.into_iter().map(|(folder, file, content)| {
        Ok(Attachment {
            folder,
            file,
            content: Box::new(content),
        })
    });
    let target = Cursor::new(Vec::new());
    let written = write(target, &manifest(), b"{\"project\":1}", attachments);
    written.unwrap().into_inner()
}

fn open(bytes: &[u8]) -> Result<TemplateFile<Cursor<&[u8]>>, ReadError> {
    TemplateFile::open(Cursor::new(bytes), LIMITS)
}

fn refusal(bytes: &[u8]) -> ReadError {
    open(bytes).err().expect("такой файл не открывают")
}

#[test]
fn everything_put_in_comes_back() {
    let bytes = packed(PICTURE);
    let mut file = open(&bytes).unwrap();
    assert_eq!(*file.manifest(), manifest());
    assert_eq!(file.project().unwrap(), b"{\"project\":1}");
    let mut picture = Vec::new();
    let name = file.manifest().media[0].clone();
    assert!(name.name().ends_with(".png"));
    file.unpack(Folder::Media, &name, &mut picture).unwrap();
    assert_eq!(picture, PICTURE);
    let mut font = Vec::new();
    let name = file.manifest().fonts[0].files[0].clone();
    file.unpack(Folder::Fonts, &name, &mut font).unwrap();
    assert_eq!(font, FONT);
}

/// Подменённая картинка не ляжет в общую папку под чужим отпечатком.
#[test]
fn a_file_that_is_not_what_its_name_says_is_refused() {
    let bytes = packed(b"something else");
    let mut file = open(&bytes).unwrap();
    let name = file.manifest().media[0].clone();
    let unpacked = file.unpack(Folder::Media, &name, std::io::sink());
    assert!(matches!(unpacked, Err(ReadError::Damaged)));
}

/// Крошечный архив, который распаковывается без конца, останавливают на пределе.
#[test]
fn a_bomb_stops_at_the_limit() {
    let zeros: &'static [u8] = vec![0; 40 << 20].leak();
    let bomb = attached(zeros, "ttf");
    let attachment = Attachment {
        folder: Folder::Fonts,
        file: bomb.clone(),
        content: Box::new(zeros),
    };
    let target = Cursor::new(Vec::new());
    let written = write(target, &manifest(), b"{}", std::iter::once(Ok(attachment)));
    let bytes = written.unwrap().into_inner();
    assert!(bytes.len() < 1 << 20);
    let mut taken = Counter(0);
    let mut file = open(&bytes).unwrap();
    let unpacked = file.unpack(Folder::Fonts, &bomb, &mut taken);
    assert!(matches!(unpacked, Err(ReadError::TooLarge(_))));
    assert!(taken.0 <= LIMITS.attachments + 1);
}

struct Counter(u64);

impl Write for Counter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Имя из описи не уводит из папки, куда распаковывают.
#[test]
fn a_name_is_never_a_path() {
    let print = "a".repeat(64);
    for name in [
        "../../.bashrc".to_owned(),
        format!("{print}.png/../x"),
        format!("/{print}.png"),
        format!("{print}."),
        format!("{print}.p/g"),
        format!("{}.png", "A".repeat(64)),
        String::new(),
    ] {
        let json = serde_json::to_string(&name).unwrap();
        assert!(
            serde_json::from_str::<AttachedFile>(&json).is_err(),
            "{name}"
        );
    }
    assert!(attached(PICTURE, "../sh").name().ends_with(".bin"));
}

#[test]
fn a_stranger_a_newer_file_and_a_torn_one_are_told_apart() {
    assert!(matches!(refusal(b"plain text"), ReadError::NotATemplate));
    assert!(matches!(refusal(b""), ReadError::NotATemplate));
    let archive = |manifest: &str| {
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        archive.start_file("template.json", options).unwrap();
        archive.write_all(manifest.as_bytes()).unwrap();
        archive.finish().unwrap().into_inner()
    };
    let other = archive(r#"{"format":"other","version":1}"#);
    assert!(matches!(refusal(&other), ReadError::NotATemplate));
    let newer = archive(r#"{"format":"fasticreator-template","version":2,"new":true}"#);
    assert!(matches!(refusal(&newer), ReadError::TooNew));
    let broken = archive(r#"{"format":"fasticreator-template","version":1}"#);
    assert!(matches!(refusal(&broken), ReadError::Damaged));
    // Подпись прежнего имени программы — тоже наш шаблон.
    for own in ["fasticreator-template", "fasticut-template"] {
        let manifest = format!(r#"{{"format":"{own}","version":1,"key":"1","edition":"1"}}"#);
        let whole = archive(&manifest);
        let mut empty = open(&whole).unwrap();
        assert!(matches!(empty.project(), Err(ReadError::Missing(_))));
    }
}

/// Испорченный где угодно файл даёт отказ, а не падение и не чужое содержимое.
#[test]
fn a_spoiled_file_never_gives_other_content() {
    let whole = packed(PICTURE);
    for at in 0..whole.len() {
        for spoiled in [whole[..at].to_vec(), {
            let mut bytes = whole.clone();
            bytes[at] ^= 0x55;
            bytes
        }] {
            let Ok(mut file) = open(&spoiled) else {
                continue;
            };
            for name in file.manifest().media.clone() {
                let mut content = Vec::new();
                if file.unpack(Folder::Media, &name, &mut content).is_ok() {
                    assert_eq!(
                        print_of(content.as_slice()).unwrap().to_string(),
                        name.print()
                    );
                }
            }
            let _any_answer = file.project();
        }
    }
}
