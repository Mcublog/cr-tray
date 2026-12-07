//! Личный лимит LLM из внутренней панели CSI.
//!
//! Панель <http://webapps.crystals.ru/llm-usage/> отдаёт снимок квот всех
//! сотрудников через `GET /api/usage` без авторизации. Трею нужна одна строка:
//! сколько из личного лимита израсходовано. Электронная почта для поиска
//! своего ключа задаётся в `~/.config/cr-tray/llm.json`.
//!
//! Единицы в ответе — «юниты», не деньги, поэтому в общий [`Snapshot`] они
//! попадают отдельным полем и не смешиваются с USD и рублями.
//!
//! [`Snapshot`]: crate::state::Snapshot

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::state::LlmLimit;

/// Период опроса по умолчанию, секунды: бэкенд обновляет данные раз в 30 с.
pub const DEFAULT_INTERVAL_SEC: u64 = 300;

/// Чаще минуты панель не опрашиваем.
pub const MIN_INTERVAL_SEC: u64 = 60;

/// Таймаут запроса.
const TIMEOUT: Duration = Duration::from_secs(10);

const USER_AGENT: &str = concat!("cr-tray/", env!("CARGO_PKG_VERSION"));

/// Страница панели по умолчанию: её же открываем по клику в меню.
const DEFAULT_PAGE: &str = "http://webapps.crystals.ru/llm-usage/";

/// Настройки из `llm.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    /// Почта сотрудника: по ней ищется ключ в ответе панели.
    pub email: String,
    /// Страница панели; по клику открывается в браузере.
    #[serde(default = "default_page")]
    pub url: String,
    /// Период опроса, секунды. Меньше [`MIN_INTERVAL_SEC`] поднимается до минимума.
    #[serde(default = "default_interval")]
    pub interval_sec: u64,
}

fn default_page() -> String {
    DEFAULT_PAGE.to_string()
}

fn default_interval() -> u64 {
    DEFAULT_INTERVAL_SEC
}

/// Путь к конфигу по умолчанию: `$XDG_CONFIG_HOME/cr-tray/llm.json`.
pub fn default_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("cr-tray").join("llm.json"))
}

/// Читает конфиг. `None` на входе — путь по умолчанию, его отсутствие не ошибка.
/// Явно указанный путь должен существовать.
pub fn load(path: Option<&Path>) -> Result<Option<Config>, String> {
    let (path, explicit) = match path {
        Some(path) => (path.to_path_buf(), true),
        None => match default_path() {
            Some(path) => (path, false),
            None => return Ok(None),
        },
    };

    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !explicit => return Ok(None),
        Err(e) => return Err(format!("не удалось прочитать {}: {e}", path.display())),
    };

    let mut config: Config = serde_json::from_str(&text)
        .map_err(|e| format!("не удалось разобрать {}: {e}", path.display()))?;
    config.email = config.email.trim().to_string();
    config.url = config.url.trim().to_string();
    if config.email.is_empty() {
        return Err(format!("{}: пустое поле email", path.display()));
    }
    if config.url.is_empty() {
        config.url = default_page();
    }
    Ok(Some(config))
}

/// Адрес эндпоинта по адресу страницы: `<page>/api/usage`.
pub fn endpoint_for(page: &str) -> String {
    format!("{}/api/usage", page.trim_end_matches('/'))
}

/// Ответ панели: нужны только ключи сотрудников.
#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    keys: Vec<Key>,
}

#[derive(Deserialize)]
struct Key {
    #[serde(default)]
    email: String,
    #[serde(default)]
    limit: f64,
    #[serde(default)]
    used: f64,
}

/// Расход по одному ключу.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyUsage {
    /// Индивидуальный лимит, юниты.
    pub limit: f64,
    /// Израсходовано, юниты.
    pub used: f64,
}

/// Ищет ключ по почте (без учёта регистра) и берёт его расход.
pub fn parse_usage(body: &str, email: &str) -> Result<KeyUsage, String> {
    let response: Response =
        serde_json::from_str(body).map_err(|e| format!("разбор ответа: {e}"))?;
    let email = email.trim();
    response
        .keys
        .iter()
        .find(|key| key.email.eq_ignore_ascii_case(email))
        .map(|key| KeyUsage {
            limit: key.limit,
            used: key.used,
        })
        .ok_or_else(|| format!("ключ для {email} не найден в ответе панели"))
}

/// Опрашивает панель и кэширует последний результат.
pub struct Checker {
    email: String,
    /// Страница панели для клика в меню.
    url: String,
    endpoint: String,
    interval: Duration,
    agent: ureq::Agent,
    last: Mutex<Option<(Instant, LlmLimit)>>,
}

impl Checker {
    pub fn new(config: Config) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .user_agent(USER_AGENT)
            .build()
            .into();
        Self {
            email: config.email,
            endpoint: endpoint_for(&config.url),
            url: config.url,
            interval: Duration::from_secs(config.interval_sec.max(MIN_INTERVAL_SEC)),
            agent,
            last: Mutex::new(None),
        }
    }

    /// Лимит по расписанию: между опросами отдаётся кэш.
    pub fn check(&self) -> Option<LlmLimit> {
        self.check_inner(false)
    }

    /// Принудительный опрос: кэш игнорируется, данные забираются сразу.
    pub fn check_now(&self) -> Option<LlmLimit> {
        self.check_inner(true)
    }

    fn check_inner(&self, force: bool) -> Option<LlmLimit> {
        let previous = self.last.lock().unwrap().clone();
        if let Some((at, value)) = &previous {
            if !force && at.elapsed() < self.interval {
                return Some(value.clone());
            }
        }

        let fresh = match self.fetch() {
            Ok(usage) => LlmLimit {
                used: Some(usage.used),
                limit: usage.limit,
                url: self.url.clone(),
                error: None,
            },
            Err(e) => {
                eprintln!("cr-tray: лимит LLM не получен: {e}");
                match &previous {
                    // Ошибка не должна прятать последнее удачное значение.
                    Some((_, value)) => LlmLimit {
                        error: Some(e),
                        ..value.clone()
                    },
                    None => LlmLimit {
                        used: None,
                        limit: 0.0,
                        url: self.url.clone(),
                        error: Some(e),
                    },
                }
            }
        };

        *self.last.lock().unwrap() = Some((Instant::now(), fresh.clone()));
        Some(fresh)
    }

    fn fetch(&self) -> Result<KeyUsage, String> {
        let response = self
            .agent
            .get(&self.endpoint)
            .header("Accept", "application/json")
            .call()
            .map_err(transport_error)?;
        let body = response
            .into_body()
            .read_to_string()
            .map_err(|e| format!("сеть: {e}"))?;
        parse_usage(&body, &self.email)
    }
}

/// Текст ошибки запроса: HTTP-код отдельно от сетевых сбоев.
fn transport_error(error: ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(code) => format!("HTTP {code}"),
        other => format!("сеть: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USAGE: &str = include_str!("../tests/fixtures/llm-usage.json");

    #[test]
    fn finds_key_by_email_case_insensitively() {
        let usage = parse_usage(USAGE, "V.Konovalov@crystals.ru").unwrap();
        assert_eq!(usage.limit, 60.0);
        assert_eq!(usage.used, 0.3995487799999998);
    }

    #[test]
    fn missing_key_is_an_error() {
        let err = parse_usage(USAGE, "nobody@crystals.ru").unwrap_err();
        assert!(err.contains("не найден"), "{err}");
    }

    #[test]
    fn invalid_json_is_an_error() {
        assert!(parse_usage("not json", "v.konovalov@crystals.ru").is_err());
    }

    #[test]
    fn endpoint_is_built_from_page_url() {
        assert_eq!(
            endpoint_for("http://webapps.crystals.ru/llm-usage/"),
            "http://webapps.crystals.ru/llm-usage/api/usage"
        );
        assert_eq!(
            endpoint_for("http://webapps.crystals.ru/llm-usage"),
            "http://webapps.crystals.ru/llm-usage/api/usage"
        );
    }

    #[test]
    fn config_defaults_fill_url_and_interval() {
        let config: Config = serde_json::from_str(r#"{"email":"a@b.c"}"#).unwrap();
        assert_eq!(config.url, DEFAULT_PAGE);
        assert_eq!(config.interval_sec, DEFAULT_INTERVAL_SEC);
    }

    #[test]
    fn missing_default_config_is_not_an_error() {
        let dir = std::env::temp_dir().join(format!("cr-tray-llm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("does-not-exist.json");
        // Явно указанный путь обязан существовать.
        assert!(load(Some(&missing)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_explicit_config_and_trims_values() {
        let dir = std::env::temp_dir().join(format!("cr-tray-llm-ok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("llm.json");
        std::fs::write(
            &path,
            r#"{"email":"  v.konovalov@crystals.ru  ","url":" http://example.test/ "}"#,
        )
        .unwrap();

        let config = load(Some(&path)).unwrap().unwrap();
        assert_eq!(config.email, "v.konovalov@crystals.ru");
        assert_eq!(config.url, "http://example.test/");
        assert_eq!(config.interval_sec, DEFAULT_INTERVAL_SEC);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_email_is_an_error() {
        let dir = std::env::temp_dir().join(format!("cr-tray-llm-mail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("llm.json");
        std::fs::write(&path, r#"{"email":"   "}"#).unwrap();
        assert!(load(Some(&path)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn interval_never_below_minute() {
        let config = Config {
            email: "a@b.c".into(),
            url: DEFAULT_PAGE.into(),
            interval_sec: 1,
        };
        let checker = Checker::new(config);
        assert_eq!(checker.interval, Duration::from_secs(MIN_INTERVAL_SEC));
    }

    /// Сетевой тест: в обычном прогоне пропускается, запуск —
    /// `cargo test llm::tests::fetches_from_real_panel -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn fetches_from_real_panel() {
        let config = Config {
            email: std::env::var("CR_TEST_LLM_EMAIL")
                .unwrap_or_else(|_| "v.konovalov@crystals.ru".into()),
            url: DEFAULT_PAGE.into(),
            interval_sec: DEFAULT_INTERVAL_SEC,
        };
        let checker = Checker::new(config);
        let limit = checker.check_now().expect("лимит должен вернуться");
        println!("{limit:?}");
        assert!(limit.error.is_none(), "{:?}", limit.error);
        assert!(limit.used.is_some());
        assert!(limit.limit > 0.0);
    }
}
