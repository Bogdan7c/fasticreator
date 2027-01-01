//! Услышит ли система любую перемену в папке.
//!
//! О своей она расскажет всегда, но на сетевом диске пишут и с другого компьютера, а в папке, которую показывает программа (FUSE), — в обход ядра. Подписку
//! система принимает и там и молчит, поэтому спрашивают не её, а вид файловой системы. Незнакомому виду не верят: лишний взгляд дешевле пропущенного отзыва права.
use std::path::Path;

/// Файловые системы, в которых всё меняется через это же ядро. Числа — из `linux/magic.h` и из самих файловых систем, и настройкой они быть не могут.
#[cfg(any(target_os = "linux", test))]
const HEARD_WHOLE: [(u32, &str); 19] = [
    (0xEF53, "ext2, ext3, ext4"),
    (0x9123_683E, "btrfs"),
    (0x5846_5342, "xfs"),
    (0xF2F5_2010, "f2fs"),
    (0xCA45_1A4E, "bcachefs"),
    (0x2FC1_2FC1, "zfs"),
    (0x3153_464A, "jfs"),
    (0x5265_4973, "reiserfs"),
    (0x3434, "nilfs2"),
    (0x0102_1994, "tmpfs"),
    (0x8584_58F6, "ramfs"),
    // Слои под ней меняют только через неё: иначе система ничего не обещает и сама.
    (0x794C_7630, "overlayfs"),
    (0xF15F, "ecryptfs"),
    (0x4D44, "fat"),
    (0x2011_BAB0, "exfat"),
    (0x5346_544E, "ntfs"),
    (0x7366_746E, "ntfs3"),
    (0x482B, "hfs+"),
    (0x9660, "iso9660"),
];

/// `false` — чужую перемену могут и не услышать, и смотреть надо самим.
pub(super) fn is_heard_whole(folder: &Path) -> bool {
    #[cfg(test)]
    if super::deaf::is_remote(folder) {
        return false;
    }
    asked_of_the_system(folder)
}

#[cfg(target_os = "linux")]
fn asked_of_the_system(folder: &Path) -> bool {
    // Папка пропала, пока о ней спрашивали: о новой скажет следующий взгляд.
    rustix::fs::statfs(folder).is_ok_and(|facts| {
        // Вид занимает 32 бита, а знак и ширина поля у разных процессоров свои.
        is_known(facts.f_type as u32)
    })
}

#[cfg(target_os = "macos")]
fn asked_of_the_system(folder: &Path) -> bool {
    /// `MNT_LOCAL`: диск хранится на этом компьютере.
    const LOCAL: u32 = 0x1000;
    rustix::fs::statfs(folder).is_ok_and(|facts| facts.f_flags & LOCAL != 0)
}

/// Спросить не у кого.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn asked_of_the_system(_: &Path) -> bool {
    false
}

#[cfg(any(target_os = "linux", test))]
fn is_known(kind: u32) -> bool {
    HEARD_WHOLE.iter().any(|(known, _)| *known == kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_network_disk_is_not_trusted() {
        for (kind, name) in [
            (0x6969, "nfs"),
            (0xFF53_4D42, "cifs"),
            (0xFE53_4D42, "smb2"),
            (0x517B, "smb"),
            (0x6573_5546, "fuse: sshfs, rclone, s3fs"),
            (0x0102_1997, "9p: папки Windows в WSL"),
            (0x00C3_6400, "ceph"),
            (0x6B41_4653, "afs"),
            (0x7461_636F, "ocfs2"),
            (0x9FA0, "proc"),
            (0, "незнакомая"),
        ] {
            assert!(!is_known(kind), "{name}");
        }
        for (kind, name) in HEARD_WHOLE {
            assert!(is_known(kind), "{name}");
        }
    }

    /// Не таблица, а сама система: о своих файлах ядро событий не даёт, хотя подписку принимает.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_system_itself_names_the_kind() {
        let own = crate::test_support::TempDir::new("volume");
        assert!(is_heard_whole(own.path()));
        assert!(!is_heard_whole(Path::new("/proc")));
        assert!(!is_heard_whole(&own.file("nowhere")));
    }
}
