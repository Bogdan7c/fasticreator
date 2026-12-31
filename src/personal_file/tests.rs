use super::*;
use crate::test_support::TempDir;

/// Нашу запись успели сменить, и в файле уже чужое: своих примет у него нет. Поймать этот миг, пока пишут двое, удаётся не каждый раз
/// (`a_foreign_file_is_never_taken_for_our_own`), а правило проверяют здесь прямо.
#[test]
fn only_our_own_text_has_our_stamp() {
    let directory = TempDir::new("personal-file-stamp");
    let path = directory.file("notes.txt");
    fs::write(&path, "ours").unwrap();
    let ours = stamp_of(&path, "ours");
    assert!(ours.is_some() && ours == FileStamp::at(&path));
    fs::write(&path, "theirs").unwrap();
    assert_eq!(stamp_of(&path, "ours"), None);
    fs::remove_file(&path).unwrap();
    assert_eq!(stamp_of(&path, "ours"), None);
}
