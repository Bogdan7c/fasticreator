//! Свободна ли видеокарта и что сказало ядро. Прогон спрашивает об этом через [`Machine`], поэтому сам проверяется без
//! карты.

use anyhow::{Context, Result, bail};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant},
};

pub trait Machine {
    /// Ждёт, пока картой никто не занят. Ошибка — не дождались или спросить не у кого.
    fn wait_until_free(&mut self) -> Result<()>;
    /// Отметка в журнале ядра: всё, что напишут после неё, относится к следующей проверке.
    fn mark(&mut self) -> Result<String>;
    /// Жалобы ядра на карту после отметки.
    fn complaints_since(&mut self, mark: &str) -> Result<Vec<String>>;
}

/// Выше этого карта занята кем-то ещё: рабочий стол в покое берёт единицы процентов.
const BUSY_PERCENT: u32 = 30;
/// Одного взгляда мало: нагрузка скачет от кадра к кадру.
const LOOKS: u32 = 5;
const BETWEEN_LOOKS: Duration = Duration::from_millis(200);
/// Сколько ждать освобождения, прежде чем сдаться.
const PATIENCE: Duration = Duration::from_secs(300);
const BETWEEN_TRIES: Duration = Duration::from_secs(5);
/// Ядро пишет о зависании не в тот же миг, когда кончается программа.
const KERNEL_LAGS: Duration = Duration::from_secs(1);

/// Карта AMD этой машины и системный журнал.
pub struct Radeon {
    /// Где карта говорит, насколько занята: рисованием и видеоблоком.
    gauges: Vec<PathBuf>,
}

impl Radeon {
    pub fn found() -> Result<Self> {
        let mut gauges = Vec::new();
        for card in fs::read_dir("/sys/class/drm").context("не читается /sys/class/drm")?
        {
            let device = card?.path().join("device");
            for name in ["gpu_busy_percent", "vcn_busy_percent"] {
                let gauge = device.join(name);
                if gauge.is_file() && !gauges.contains(&gauge) {
                    gauges.push(gauge);
                }
            }
        }
        if gauges.is_empty() {
            bail!("не у кого спросить, свободна ли карта: нет gpu_busy_percent в /sys/class/drm");
        }
        Ok(Self { gauges })
    }

    /// Самый занятый из измерителей за несколько взглядов.
    fn busiest(&self) -> Result<u32> {
        let mut most = 0;
        for _ in 0..LOOKS {
            for gauge in &self.gauges {
                let said = fs::read_to_string(gauge)
                    .with_context(|| format!("не читается {}", gauge.display()))?;
                let percent: u32 = said
                    .trim()
                    .parse()
                    .with_context(|| format!("{}: не число: {said}", gauge.display()))?;
                most = most.max(percent);
            }
            thread::sleep(BETWEEN_LOOKS);
        }
        Ok(most)
    }
}

impl Machine for Radeon {
    fn wait_until_free(&mut self) -> Result<()> {
        let until = Instant::now() + PATIENCE;
        loop {
            let busy = self.busiest()?;
            if busy <= BUSY_PERCENT {
                return Ok(());
            }
            if Instant::now() >= until {
                bail!(
                    "карта занята кем-то ещё: {busy}% — ждали {} с",
                    PATIENCE.as_secs()
                );
            }
            thread::sleep(BETWEEN_TRIES);
        }
    }

    fn mark(&mut self) -> Result<String> {
        let said = journal(&["-n", "1", "--show-cursor"])?;
        let cursor = said
            .lines()
            .find_map(|line| line.strip_prefix("-- cursor: "));
        cursor
            .map(str::to_owned)
            .context("журнал ядра не назвал отметку: читать после проверки будет нечего")
    }

    fn complaints_since(&mut self, mark: &str) -> Result<Vec<String>> {
        thread::sleep(KERNEL_LAGS);
        let said = journal(&["--after-cursor", mark])?;
        Ok(complaints(&said))
    }
}

fn journal(more: &[&str]) -> Result<String> {
    let output = Command::new("journalctl")
        .args(["--dmesg", "--no-pager", "--quiet"])
        .args(more)
        .output()
        .context("не запустился journalctl")?;
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr);
        bail!("journalctl: {} {why}", output.status);
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Строки журнала о беде с картой. Жалобы других устройств (диск, сеть) прогона не касаются.
pub fn complaints(journal: &str) -> Vec<String> {
    const OURS: [&str; 2] = ["amdgpu", "[drm"];
    const TROUBLES: [&str; 6] = [
        "*error*",
        "timeout",
        "timed out",
        "reset",
        "fault",
        "wedged",
    ];
    journal
        .lines()
        .filter(|line| {
            let line = line.to_lowercase();
            OURS.iter().any(|word| line.contains(word))
                && TROUBLES.iter().any(|word| line.contains(word))
        })
        .map(str::to_owned)
        .collect()
}

/// Замок на файле. Пока он жив, второй такой прогон на этой машине не начнётся.
pub fn lock(path: &Path) -> Result<File> {
    let file = File::options()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("не открылся замок {}", path.display()))?;
    if file.try_lock().is_err() {
        bail!(
            "уже идёт другой прогон на карте (замок {}): два кодирования разом недопустимы",
            path.display()
        );
    }
    Ok(file)
}
