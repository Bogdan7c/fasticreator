//! Когда это было — словами и по часам человека: «today at 5:03».
use jiff::{ToSpan as _, ZonedDateTime, tz::TimeZone};
use std::time::SystemTime;

/// Миг `then`, каким его назвали бы сейчас. Часов и дат компьютера не спросить — так и сказано.
pub fn when(then: SystemTime, now: SystemTime) -> String {
    when_in(&TimeZone::system(), then, now)
}

fn when_in(zone: &TimeZone, then: SystemTime, now: SystemTime) -> String {
    let here = |moment: SystemTime| {
        let moment = ZonedDateTime::try_from(moment).ok()?;
        Some(moment.with_time_zone(zone.clone()))
    };
    let (Some(then), Some(now)) = (here(then), here(now)) else {
        return "at an unknown time".to_owned();
    };
    let (day, today) = (then.date(), now.date());
    let clock = then.strftime("%-H:%M");
    if day == today {
        return format!("today at {clock}");
    }
    if today
        .checked_sub(1.day())
        .is_ok_and(|yesterday| day == yesterday)
    {
        return format!("yesterday at {clock}");
    }
    let date = match day.year() == today.year() {
        true => then.strftime("%-d %B"),
        false => then.strftime("%-d %B %Y"),
    };
    format!("on {date} at {clock}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Ночь перемены года в Киеве: день человека — не день по Гринвичу.
    #[test]
    fn a_moment_is_told_by_the_clock_of_the_person() {
        let zone = TimeZone::get("Europe/Kyiv").unwrap();
        // 1 января 2027 года, 00:30 в Киеве.
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_756_200);
        let told = |minutes: u64| when_in(&zone, now - Duration::from_secs(minutes * 60), now);
        assert_eq!(told(0), "today at 0:30");
        assert_eq!(told(27), "today at 0:03");
        assert_eq!(told(31), "yesterday at 23:59");
        assert_eq!(told(60 * 24 * 3), "on 29 December 2026 at 0:30");
        let later = now + Duration::from_secs(60 * 60 * 24 * 40);
        assert_eq!(when_in(&zone, now, later), "on 1 January at 0:30");
    }
}
