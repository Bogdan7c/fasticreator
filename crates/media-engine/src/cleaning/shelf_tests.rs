use super::*;
use crate::timeline::VoiceShelf;

/// Своя папка теста, пустая в начале.
fn empty_folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("fasticreator-{name}-{}", std::process::id()));
    if folder.exists() {
        fs::remove_dir_all(&folder).unwrap();
    }
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn voice(folder: &Path, content: &str) -> VoiceFile {
    let source = folder.join("source.wav");
    fs::write(&source, content).unwrap();
    VoiceFile {
        source,
        channels: 2,
        shelf: VoiceShelf::new(folder.join("shelf")),
    }
}

fn piece(samples: Vec<f32>) -> CleanPiece {
    CleanPiece {
        channels: 1,
        samples,
    }
}

/// После любой перемены исходника старый чистый звук к нему больше не относится.
#[test]
fn changed_file_forgets_its_clean_sound() {
    let folder = empty_folder("shelf-change");
    let file = voice(&folder, "first");
    let known = VoiceFolder::of(&file).unwrap();
    known.claim().unwrap();
    known.write(Piece(3), &piece(vec![0.5; 10])).unwrap();
    assert!(VoiceFolder::of(&file).unwrap().has(Piece(3)));
    assert!(!known.has(Piece(4)));
    let mono = VoiceFile {
        channels: 1,
        ..file.clone()
    };
    assert!(!VoiceFolder::of(&mono).unwrap().has(Piece(3)));
    voice(&folder, "another content");
    assert!(!VoiceFolder::of(&file).unwrap().has(Piece(3)));
    fs::remove_file(&file.source).unwrap();
    let missing = VoiceFolder::of(&file).err();
    assert_eq!(missing, Some(EngineError::SourceMissing(file.source)));
}

/// Обрывок чужого или недописанного файла не звучит: кусок посчитают заново.
#[test]
fn damaged_piece_is_thrown_away() {
    let folder = empty_folder("shelf-damage");
    let known = VoiceFolder::of(&voice(&folder, "source")).unwrap();
    known.claim().unwrap();
    for damage in [&b""[..], b"FCV", b"RIFF\x01\0\0\0", b"FCV1\x09\0\0\0"] {
        fs::write(known.path(Piece(0)), damage).unwrap();
        assert!(known.open(Piece(0)).is_none());
        assert!(!known.has(Piece(0)));
    }
}

/// За концом сохранённого звука тишина, а один канал звучит в обоих.
#[test]
fn short_piece_ends_with_silence() {
    let folder = empty_folder("shelf-short");
    let known = VoiceFolder::of(&voice(&folder, "source")).unwrap();
    known.claim().unwrap();
    known.write(Piece(0), &piece(vec![0.1, 0.2, 0.3])).unwrap();
    let open = known.open(Piece(0)).unwrap();
    let mut heard = [9.0; 8];
    open.read(1, 2, &mut heard).unwrap();
    assert_eq!(heard, [0.2, 0.2, 0.3, 0.3, 0.0, 0.0, 0.0, 0.0]);
    open.read(PIECE, 2, &mut heard).unwrap();
    assert_eq!(heard, [0.0; 8]);
}

/// Место освобождают папки, которые дольше всех не нужны; нужные недавно и чужие остаются.
#[test]
fn only_long_unused_folders_are_removed() {
    let shelf = empty_folder("shelf-tidy");
    let day = RECENT.as_secs();
    let add = |name: &str, age: u64| {
        let folder = shelf.join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("000000"), vec![0; 1000]).unwrap();
        let mark = File::create(folder.join(USED_MARK)).unwrap();
        let used = SystemTime::now() - Duration::from_secs(age);
        mark.set_modified(used).unwrap();
        folder
    };
    let oldest = add("00000000000000aa", 9 * day);
    let older = add("00000000000000bb", 5 * day);
    let recent = add("00000000000000cc", 60);
    let foreign = add("my documents", 99 * day);
    tidy(&shelf, 2000).unwrap();
    assert!(!oldest.exists() && older.exists());
    tidy(&shelf, 0).unwrap();
    assert!(!older.exists() && recent.exists() && foreign.exists());
    assert!(tidy(&shelf.join("nothing"), 0).is_err());
}
