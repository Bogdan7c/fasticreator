//! Кому открывают: коннектор, отпечаток его секрета и страницы, с которых ему можно стучаться.
use protocol::{ConnectorId, Knock, Secret};
use sha2::{Digest, Sha256};
use std::fmt;
use subtle::ConstantTimeEq;

/// Коннектор, которому открывают дверь. Прав здесь нет: их ядру говорит владелец.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    pub connector: ConnectorId,
    pub secret: SecretPrint,
    /// Программе вне браузера страницы не нужны, а странице, которой здесь нет, секрет не поможет.
    pub pages: Vec<Origin>,
}

/// Отпечаток секрета. Самого секрета по нему не узнать, поэтому хранят его, а не секрет.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SecretPrint([u8; 32]);

/// Строка не похожа на отпечаток.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("expected 64 hexadecimal digits")]
pub struct BadPrint;

impl SecretPrint {
    pub fn of(secret: &Secret) -> Self {
        Self(Sha256::digest(secret.reveal()).into())
    }

    /// Обратно из текста, который дал [`fmt::Display`].
    pub fn read(text: &str) -> Result<Self, BadPrint> {
        let mut print = [0; 32];
        if text.len() != print.len() * 2 || !text.is_ascii() {
            return Err(BadPrint);
        }
        for (byte, digits) in print.iter_mut().zip(text.as_bytes().chunks(2)) {
            let digits = str::from_utf8(digits).map_err(|_| BadPrint)?;
            *byte = u8::from_str_radix(digits, 16).map_err(|_| BadPrint)?;
        }
        Ok(Self(print))
    }

    fn is_of(&self, secret: &Secret) -> bool {
        self.0.ct_eq(&Self::of(secret).0).into()
    }
}

impl fmt::Display for SecretPrint {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(out, "{byte:02x}"))
    }
}

impl fmt::Debug for SecretPrint {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("SecretPrint(hidden)")
    }
}

/// Откуда страница, словами браузера: «https://example.com», «http://localhost:5173».
///
/// `null` источником не бывает: так браузер называет и файл с диска, и любую чужую страницу в закрытой рамке.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Origin(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("expected an address of a site, like https://example.com or http://localhost:5173")]
pub struct BadOrigin;

impl Origin {
    /// Длиннее не бывает имени сайта (253 знака) вместе со схемой и портом.
    const LONGEST: usize = 300;

    pub fn new(text: &str) -> Result<Self, BadOrigin> {
        if text.len() > Self::LONGEST || !text.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(BadOrigin);
        }
        let text = text.to_ascii_lowercase();
        let (scheme, host) = text.split_once("://").ok_or(BadOrigin)?;
        let is_scheme = scheme.starts_with(|first: char| first.is_ascii_lowercase())
            && scheme
                .chars()
                .all(|sign| sign.is_ascii_alphanumeric() || "+-.".contains(sign));
        let is_host = !host.is_empty() && !host.contains(['/', '\\', '@', '*', '?', '#', ',']);
        if !is_scheme || !is_host {
            return Err(BadOrigin);
        }
        // Обычный порт браузер не пишет, а человек мог и написать.
        let usual_port = match scheme {
            "http" => ":80",
            "https" => ":443",
            _ => "",
        };
        let host = host.strip_suffix(usual_port).unwrap_or(host);
        Ok(Self(format!("{scheme}://{host}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0)
    }
}

/// Все пропуска.
#[derive(Debug, Default)]
pub(crate) struct Passes(Vec<Pass>);

impl Passes {
    pub fn new(passes: Vec<Pass>) -> Self {
        Self(passes)
    }

    /// Тот ли это, за кого себя выдаёт. `page` — откуда страница, если стучится браузер.
    pub fn admits(&self, knock: &Knock, page: Option<&Origin>) -> bool {
        let named = self.0.iter().find(|pass| pass.connector == knock.connector);
        // Сверяют и у того, кого нет: по времени ответа имён не подобрать.
        let print = named.map_or(SecretPrint([0; 32]), |pass| pass.secret);
        let is_his = print.is_of(&knock.secret);
        named.is_some_and(|pass| is_his && pass.lets_from(page))
    }

    pub fn has(&self, connector: &ConnectorId) -> bool {
        self.0.iter().any(|pass| pass.connector == *connector)
    }

    /// Стоит ли вообще говорить с этой страницей.
    pub fn knows_page(&self, page: &Origin) -> bool {
        self.0.iter().any(|pass| pass.lets_from(Some(page)))
    }

    /// Действует ли ещё пропуск, по которому пустили раньше.
    pub fn still_admits(
        &self,
        connector: &ConnectorId,
        secret: SecretPrint,
        page: Option<&Origin>,
    ) -> bool {
        self.0.iter().any(|pass| {
            pass.connector == *connector && pass.secret == secret && pass.lets_from(page)
        })
    }
}

impl Pass {
    fn lets_from(&self, page: Option<&Origin>) -> bool {
        page.is_none_or(|page| self.pages.contains(page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(sign: char) -> Secret {
        Secret::new(sign.to_string().repeat(43)).unwrap()
    }

    fn knock(connector: &str, sign: char) -> Knock {
        Knock {
            connector: ConnectorId::new(connector).unwrap(),
            secret: secret(sign),
        }
    }

    #[test]
    fn a_print_survives_a_file_and_tells_nothing_when_printed() {
        let print = SecretPrint::of(&secret('a'));
        assert_eq!(SecretPrint::read(&print.to_string()), Ok(print));
        assert!(!format!("{print:?}").contains(&print.to_string()));
        for broken in ["", "00", &"g".repeat(64), &"é".repeat(32)] {
            assert_eq!(SecretPrint::read(broken), Err(BadPrint), "{broken}");
        }
    }

    #[test]
    fn only_the_right_secret_of_the_named_connector_opens() {
        let page = Origin::new("http://localhost:5173").unwrap();
        let other = Origin::new("http://localhost:5174").unwrap();
        let passes = Passes::new(vec![Pass {
            connector: ConnectorId::new("captions").unwrap(),
            secret: SecretPrint::of(&secret('a')),
            pages: vec![page.clone()],
        }]);
        assert!(passes.admits(&knock("captions", 'a'), None));
        assert!(passes.admits(&knock("captions", 'a'), Some(&page)));
        assert!(!passes.admits(&knock("captions", 'a'), Some(&other)));
        assert!(!passes.admits(&knock("captions", 'b'), None));
        assert!(!passes.admits(&knock("caption", 'a'), None));
        assert!(!Passes::default().admits(&knock("captions", 'a'), None));
    }

    #[test]
    fn an_origin_is_the_one_a_browser_would_name() {
        let same = |text: &str| Origin::new(text).unwrap().to_string();
        assert_eq!(same("HTTPS://Example.com:443"), "https://example.com");
        assert_eq!(same("http://localhost:5173"), "http://localhost:5173");
        assert_eq!(same("http://[::1]:80"), "http://[::1]");
        assert_eq!(same("chrome-extension://abc"), "chrome-extension://abc");
        for foreign in [
            "null",
            "",
            "example.com",
            "https://",
            "https://example.com/",
            "https://*.example.com",
            "https://a@b",
            "://a",
            "https://a b",
        ] {
            assert_eq!(Origin::new(foreign), Err(BadOrigin), "{foreign}");
        }
    }
}
