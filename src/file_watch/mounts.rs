//! На каком диске лежит файл: на здешнем или за сетью. Сам сервер об этом не спрашивают: мёртвый повесил бы и такой вопрос. Отвечает таблица подключённых дисков, её держит ядро.
use std::{
    ffi::OsString,
    fs,
    path::{Component, Path, PathBuf},
};

/// Дальше по ссылкам не ходят: столько разрешает и само ядро, а ссылка на саму себя водила бы вечно.
const MOST_LINKS: usize = 40;

/// Подключённые диски: где стоят и за сетью ли.
#[derive(Default)]
pub(super) struct Mounts(Vec<(PathBuf, IsFar)>);

type IsFar = bool;

impl Mounts {
    pub(super) fn now() -> Self {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::ffi::OsStringExt as _;
            let table = fs::read("/proc/self/mountinfo");
            let table =
                table.inspect_err(|error| eprintln!("Подключённых дисков не узнать: {error}"));
            Self::read(&table.unwrap_or_default(), OsString::from_vec)
        }
        #[cfg(not(target_os = "linux"))]
        Self::default()
    }

    /// Разбирает `mountinfo`. Место диска стоит пятым, вид — первым после одинокой черты.
    #[cfg(any(target_os = "linux", test))]
    fn read(table: &[u8], name: impl Fn(Vec<u8>) -> OsString) -> Self {
        let lines = table.split(|byte| *byte == b'\n');
        let mounts = lines.filter_map(|line| {
            let mut words = line.split(|byte| *byte == b' ');
            let place = words.nth(4)?;
            let kind = words.skip_while(|word| *word != b"-").nth(1)?;
            Some((PathBuf::from(name(unescaped(place))), is_far_kind(kind)))
        });
        Self(mounts.collect())
    }

    /// То же вместе со ссылками на пути к файлу. За ними ходят на диск, но останавливаются, как только дошли до сетевой папки: дальше спрашивать пришлось бы уже её.
    pub(super) fn leads_far(&self, path: &Path) -> bool {
        self.leads_far_by(path, &|own| fs::read_link(own).ok())
    }

    fn leads_far_by(&self, path: &Path, link: &dyn Fn(&Path) -> Option<PathBuf>) -> bool {
        let mut path = path.to_owned();
        for _ in 0..MOST_LINKS {
            let mut so_far = PathBuf::new();
            let mut parts = path.components();
            let mut leads_to = None;
            while let Some(part) = parts.next() {
                if part == Component::ParentDir {
                    // Ссылки до этого места уже пройдены: наверху — настоящая папка.
                    so_far.pop();
                    continue;
                }
                so_far.push(part);
                if self.is_far(&so_far) {
                    return true;
                }
                if let (Component::Normal(_), Some(target)) = (part, link(&so_far)) {
                    let folder = so_far.parent().unwrap_or(&so_far);
                    leads_to = Some(folder.join(target).join(parts.as_path()));
                    break;
                }
            }
            match leads_to {
                Some(next) => path = next,
                None => return false,
            }
        }
        false
    }

    /// За сетью ли это, судя по одному имени. Диск — тот, чьё место ближе всех; один поверх другого — верхний.
    pub(super) fn is_far(&self, place: &Path) -> bool {
        #[cfg(test)]
        if crate::disk_news::deaf::is_remote(place) {
            return true;
        }
        if is_network_name(place) {
            return true;
        }
        let over = self.0.iter().filter(|(own, _)| place.starts_with(own));
        let nearest = over.max_by_key(|(own, _)| own.components().count());
        nearest.is_some_and(|(_, is_far)| *is_far)
    }
}

/// Имя, которое само говорит о сети: `\\\\server\\share`. Сетевая папка под буквой диска так не видна, и её считают здешней.
fn is_network_name(place: &Path) -> bool {
    use std::path::Prefix;
    let Some(Component::Prefix(prefix)) = place.components().next() else {
        return false;
    };
    matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
}

/// Пробелы и косые черты в именах таблица пишет восьмеричными числами.
#[cfg(any(target_os = "linux", test))]
fn unescaped(word: &[u8]) -> Vec<u8> {
    let mut plain = Vec::with_capacity(word.len());
    let mut rest = word;
    while let [first, others @ ..] = rest {
        let code = (*first == b'\\').then(|| others.get(..3)).flatten();
        let code = code.and_then(|digits| std::str::from_utf8(digits).ok());
        let code = code.and_then(|digits| u8::from_str_radix(digits, 8).ok());
        plain.push(code.unwrap_or(*first));
        rest = if code.is_some() { &others[3..] } else { others };
    }
    plain
}

/// Виды дисков, за которыми стоит чужая программа или другой компьютер: они и зависают. `fuse.` — то, что показывает программа (sshfs, rclone), `autofs` подключает сервер от первого же взгляда.
/// Незнакомый вид считают здешним: сетевых немного, и новые появляются раз в десятилетие. Не настройка: это имена самого ядра.
#[cfg(any(target_os = "linux", test))]
fn is_far_kind(kind: &[u8]) -> bool {
    const FAR: [&[u8]; 14] = [
        b"nfs", b"nfs4", b"cifs", b"smb3", b"smbfs", b"9p", b"afs", b"ceph", b"ncpfs", b"coda",
        b"ocfs2", b"gfs2", b"lustre", b"autofs",
    ];
    FAR.contains(&kind) || kind.starts_with(b"fuse.")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{collections::HashMap, os::unix::ffi::OsStringExt as _};

    const TABLE: &str = "\
22 1 0:20 / / rw,relatime shared:1 - btrfs /dev/nvme0n1p2 rw
30 22 0:25 / /home rw - btrfs /dev/nvme0n1p2 rw
41 22 0:40 / /mnt/old\\040server rw shared:9 master:2 - nfs4 nas:/films rw
42 22 0:41 / /mnt/stick rw - fuseblk /dev/sdb1 rw
43 41 0:42 / /mnt/old\\040server/near rw - ext4 /dev/sdc1 rw
44 30 0:43 / /home/me/cloud rw - fuse.rclone cloud: rw
45 22 0:44 / /net rw - autofs auto.net rw";

    #[test]
    fn a_server_is_known_by_the_table_of_mounts() {
        let mounts = Mounts::read(TABLE.as_bytes(), OsString::from_vec);
        let links = HashMap::from([
            ("/home/me/films", "/mnt/old server/2026"),
            ("/home/me/near", "work"),
            ("/home/me/loop", "loop"),
            ("/home/me/deep", "../me/films"),
        ]);
        let link = |path: &Path| {
            assert!(!path.starts_with("/net"), "спросили сам диск: {path:?}");
            links.get(path.to_str().unwrap()).map(PathBuf::from)
        };
        for (path, is_far) in [
            ("/home/me/voice.wav", false),
            ("/mnt/old server/take.mov", true),
            // Дорога к нему идёт через сервер.
            ("/mnt/old server/near/take.mov", true),
            ("/mnt/stick/take.mov", false),
            ("/home/me/cloud/take.mov", true),
            ("/net/nas/take.mov", true),
            ("/home/me/films/take.mov", true),
            ("/home/me/deep/take.mov", true),
            ("/home/me/near/take.mov", false),
            ("/home/me/loop/take.mov", false),
        ] {
            assert_eq!(
                mounts.leads_far_by(Path::new(path), &link),
                is_far,
                "{path}"
            );
        }
    }

    /// Настоящая таблица этой машины: свой диск за сетью не стоит.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_own_disk_is_near() {
        let folder = crate::test_support::TempDir::new("mounts");
        let mounts = Mounts::now();
        assert!(!mounts.0.is_empty());
        let own = folder.file("voice.wav");
        assert!(!mounts.is_far(&own) && !mounts.leads_far(&own));
    }
}
