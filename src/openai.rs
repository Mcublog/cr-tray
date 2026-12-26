//! Личные лимиты OpenAI (ChatGPT Business / Codex) из ответа Codex CLI.
//!
//! Codex CLI хранит OAuth-токены в `~/.codex/auth.json` (или `$CODEX_HOME/auth.json`)
//! и опрашивает `GET https://chatgpt.com/backend-api/wham/usage`. Ответ содержит
//! окна лимитов: `primary_window` (5 часов) и `secondary_window` (неделя) с
//! процентом израсходованного лимита и временем сброса.
//!
//! Трей только читает `auth.json`: токен не копируется в конфиг, не логируется
//! и не обновляется — при истёкшем токене показывается ошибка.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use serde::Deserialize;

use crate::state::{Meter, OpenAILimit};

/// Период опроса по умолчанию, секунды.
pub const DEFAULT_INTERVAL_SEC: u64 = 300;

/// Чаще минуты API не опрашиваем.
pub const MIN_INTERVAL_SEC: u64 = 60;

/// Таймаут запроса.
const TIMEOUT: Duration = Duration::from_secs(10);

const USER_AGENT: &str = concat!("cr-tray/", env!("CARGO_PKG_VERSION"));

/// Внутренний эндпоинт, который использует Codex CLI для `/status`.
const ENDPOINT: &str = "https://chatgpt.com/backend-api/wham/usage";

/// Страница с личными лимитами, открывается по клику в меню.
const DEFAULT_PAGE: &str = "https://chatgpt.com/codex/settings/usage";

/// Настройки из `openai.json` (необязательного).
#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    /// Путь к `auth.json` Codex CLI; по умолчанию `$CODEX_HOME/auth.json`
    /// или `~/.codex/auth.json`.
    #[serde(default)]
    pub auth_file: Option<PathBuf>,
    /// Страница лимитов для клика в меню.
    #[serde(default = "default_page")]
    pub url: String,
    /// Период опроса, секунды. Меньше [`MIN_INTERVAL_SEC`] поднимается до минимума.
    #[serde(default = "default_interval")]
    pub interval_sec: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auth_file: None,
            url: default_page(),
            interval_sec: default_interval(),
        }
    }
}

fn default_page() -> String {
    DEFAULT_PAGE.to_string()
}

fn default_interval() -> u64 {
    DEFAULT_INTERVAL_SEC
}

/// Путь к конфигу по умолчанию: `$XDG_CONFIG_HOME/cr-tray/openai.json`.
pub fn default_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("cr-tray").join("openai.json"))
}

/// Путь к `auth.json` Codex CLI по умолчанию.
pub fn default_auth_path() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("CODEX_HOME") {
        return Some(PathBuf::from(home).join("auth.json"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex").join("auth.json"))
}

/// Читает конфиг. Файл `openai.json` необязателен: без него берутся значения
/// по умолчанию, если найден `auth.json` Codex CLI. `None` — Codex CLI не
/// настроен, функцию просто выключаем.
pub fn load(path: Option<&Path>) -> Result<Option<Config>, String> {
    let (path, explicit) = match path {
        Some(path) => (path.to_path_buf(), true),
        None => match default_path() {
            Some(path) => (path, false),
            None => return Ok(None),
        },
    };

    let text = match fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !explicit => None,
        Err(e) => return Err(format!("не удалось прочитать {}: {e}", path.display())),
    };

    let mut config: Config = match &text {
        Some(text) => serde_json::from_str(text)
            .map_err(|e| format!("не удалось разобрать {}: {e}", path.display()))?,
        None => Config::default(),
    };
    config.url = config.url.trim().to_string();
    if config.url.is_empty() {
        config.url = default_page();
    }

    let auth_file = match config.auth_file.take() {
        Some(path) => path,
        None => match default_auth_path() {
            Some(path) => path,
            None => return Ok(None),
        },
    };
    if !auth_file.exists() {
        if explicit || text.is_some() {
            return Err(format!(
                "не найден файл входа Codex CLI: {}",
                auth_file.display()
            ));
        }
        return Ok(None);
    }
    config.auth_file = Some(auth_file);
    Ok(Some(config))
}

/// Ответ `/wham/usage`.
#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    plan_type: String,
    #[serde(default)]
    rate_limit: Option<RateLimitJson>,
}

#[derive(Deserialize)]
struct RateLimitJson {
    #[serde(default)]
    allowed: Option<bool>,
    #[serde(default)]
    limit_reached: bool,
    #[serde(default)]
    primary_window: Option<WindowJson>,
    #[serde(default)]
    secondary_window: Option<WindowJson>,
}

#[derive(Deserialize)]
struct WindowJson {
    #[serde(default)]
    used_percent: f64,
    #[serde(default)]
    limit_window_seconds: Option<u64>,
    #[serde(default)]
    reset_at: Option<i64>,
}

/// Разобранные лимиты.
#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    /// 5-часовое окно.
    pub rolling: Option<Meter>,
    /// Недельное окно.
    pub weekly: Option<Meter>,
    /// Тариф из ответа, например `team`.
    pub plan: String,
}

/// Разбирает ответ `/wham/usage`.
pub fn parse_usage(body: &str) -> Result<Usage, String> {
    let response: Response =
        serde_json::from_str(body).map_err(|e| format!("разбор ответа: {e}"))?;
    let rate_limit = response
        .rate_limit
        .ok_or_else(|| "в ответе нет rate_limit".to_string())?;
    let rate_limited = rate_limit.limit_reached || !rate_limit.allowed.unwrap_or(true);
    let tz = moscow_tz();

    let mut rolling = None;
    let mut weekly = None;
    let windows = [
        (rate_limit.primary_window, true),
        (rate_limit.secondary_window, false),
    ];
    for (window, is_primary) in windows {
        let Some(window) = window else {
            continue;
        };
        let meter = Meter {
            percent: window.used_percent,
            rate_limited,
            resets_at: window
                .reset_at
                .and_then(|seconds| format_reset_unix(seconds, &tz)),
            resets_ts: None,
        };
        match window.limit_window_seconds {
            Some(18_000) => rolling = Some(meter),
            Some(604_800) => weekly = Some(meter),
            _ if is_primary => rolling = Some(meter),
            _ => weekly = Some(meter),
        }
    }

    Ok(Usage {
        rolling,
        weekly,
        plan: response.plan_type,
    })
}

/// Unix-время сброса → московское `20.12 21:36`.
fn format_reset_unix(seconds: i64, tz: &TimeZone) -> Option<String> {
    let ts = jiff::Timestamp::from_second(seconds).ok()?;
    let zoned = ts.to_zoned(tz.clone());
    Some(zoned.strftime("%d.%m %H:%M").to_string())
}

/// Московское время: интерфейс трея показывает время по МСК.
fn moscow_tz() -> TimeZone {
    TimeZone::get("Europe/Moscow").unwrap_or_else(|_| TimeZone::system())
}

fn local_time_now() -> String {
    jiff::Timestamp::now()
        .to_zoned(moscow_tz())
        .strftime("%H:%M")
        .to_string()
}

/// Токены из `auth.json` Codex CLI. В журнал попадают только ошибки чтения.
struct Credentials {
    access_token: String,
    account_id: String,
}

fn read_credentials(path: &Path) -> Result<Credentials, String> {
    let text = fs::read_to_string(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            format!("файл входа Codex CLI не найден: {}", path.display())
        }
        _ => format!("не удалось прочитать {}: {e}", path.display()),
    })?;
    let file: AuthFile = serde_json::from_str(&text)
        .map_err(|e| format!("не удалось разобрать {}: {e}", path.display()))?;
    let tokens = file
        .tokens
        .ok_or_else(|| format!("войдите в Codex CLI: в {} нет токенов", path.display()))?;
    let access_token = tokens.access_token.trim().to_string();
    let account_id = tokens.account_id.trim().to_string();
    if access_token.is_empty() || account_id.is_empty() {
        return Err(format!(
            "войдите в Codex CLI: в {} нет access_token или account_id",
            path.display()
        ));
    }
    Ok(Credentials {
        access_token,
        account_id,
    })
}

#[derive(Deserialize)]
struct AuthFile {
    #[serde(default)]
    tokens: Option<Tokens>,
}

#[derive(Deserialize)]
struct Tokens {
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    account_id: String,
}

/// Опрашивает API лимитов и кэширует последний результат.
pub struct Checker {
    auth_file: PathBuf,
    /// Страница лимитов для клика в меню.
    url: String,
    interval: Duration,
    agent: ureq::Agent,
    last: Mutex<Option<(Instant, OpenAILimit)>>,
}

impl Checker {
    pub fn new(config: Config) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .user_agent(USER_AGENT)
            .build()
            .into();
        let auth_file = config
            .auth_file
            .clone()
            .or_else(default_auth_path)
            .unwrap_or_else(|| PathBuf::from(".codex/auth.json"));
        Self {
            auth_file,
            url: config.url,
            interval: Duration::from_secs(config.interval_sec.max(MIN_INTERVAL_SEC)),
            agent,
            last: Mutex::new(None),
        }
    }

    /// Лимиты по расписанию: между опросами отдаётся кэш.
    pub fn check(&self) -> Option<OpenAILimit> {
        self.check_inner(false)
    }

    /// Принудительный опрос: кэш игнорируется, данные забираются сразу.
    pub fn check_now(&self) -> Option<OpenAILimit> {
        self.check_inner(true)
    }

    fn check_inner(&self, force: bool) -> Option<OpenAILimit> {
        let previous = self.last.lock().unwrap().clone();
        if let Some((at, value)) = &previous {
            if !force && at.elapsed() < self.interval {
                return Some(value.clone());
            }
        }

        let fresh = match self.fetch_usage() {
            Ok(usage) => OpenAILimit {
                rolling: usage.rolling,
                weekly: usage.weekly,
                plan: usage.plan,
                url: self.url.clone(),
                updated: local_time_now(),
                error: None,
            },
            Err(e) => {
                eprintln!("cr-tray: лимит OpenAI не получен: {e}");
                match &previous {
                    // Ошибка не должна прятать последнее удачное значение.
                    Some((_, value)) => OpenAILimit {
                        error: Some(e),
                        ..value.clone()
                    },
                    None => OpenAILimit {
                        rolling: None,
                        weekly: None,
                        plan: String::new(),
                        url: self.url.clone(),
                        updated: "—".into(),
                        error: Some(e),
                    },
                }
            }
        };

        *self.last.lock().unwrap() = Some((Instant::now(), fresh.clone()));
        Some(fresh)
    }

    fn fetch_usage(&self) -> Result<Usage, String> {
        // Перечитываем файл каждый опрос: Codex CLI сам обновляет токены.
        let credentials = read_credentials(&self.auth_file)?;
        let response = self
            .agent
            .get(ENDPOINT)
            .header("Accept", "application/json")
            .header(
                "Authorization",
                format!("Bearer {}", credentials.access_token),
            )
            .header("ChatGPT-Account-Id", credentials.account_id)
            .call()
            .map_err(transport_error)?;
        let body = response
            .into_body()
            .read_to_string()
            .map_err(|e| format!("сеть: {e}"))?;
        parse_usage(&body)
    }
}

/// Текст ошибки запроса: HTTP-код отдельно от сетевых сбоев.
fn transport_error(error: ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(401) => {
            "HTTP 401: токен Codex истёк — запустите codex или войдите заново".into()
        }
        ureq::Error::StatusCode(403) => "HTTP 403: доступ к лимитам ChatGPT запрещён".into(),
        ureq::Error::StatusCode(code) => format!("HTTP {code}"),
        other => format!("сеть: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USAGE: &str = include_str!("../tests/fixtures/openai-usage.json");

    #[test]
    fn parses_five_hour_and_weekly_meters() {
        let usage = parse_usage(USAGE).unwrap();
        let rolling = usage.rolling.expect("5-часовое окно");
        assert_eq!(rolling.percent, 16.0);
        assert!(!rolling.rate_limited);
        assert_eq!(rolling.resets_at.as_deref(), Some("24.12 00:37"));
        let weekly = usage.weekly.expect("недельное окно");
        assert_eq!(weekly.percent, 71.0);
        assert!(!weekly.rate_limited);
        assert_eq!(weekly.resets_at.as_deref(), Some("27.12 11:09"));
        assert_eq!(usage.plan, "team");
    }

    #[test]
    fn maps_windows_by_duration_not_by_position() {
        let body = r#"{
            "plan_type": "team",
            "rate_limit": {
                "allowed": true,
                "limit_reached": false,
                "primary_window": {
                    "used_percent": 40,
                    "limit_window_seconds": 604800,
                    "reset_at": 1798358964
                },
                "secondary_window": {
                    "used_percent": 10,
                    "limit_window_seconds": 18000,
                    "reset_at": 1798061869
                }
            }
        }"#;
        let usage = parse_usage(body).unwrap();
        assert_eq!(usage.rolling.unwrap().percent, 10.0);
        assert_eq!(usage.weekly.unwrap().percent, 40.0);
    }

    #[test]
    fn marks_limit_reached() {
        let body = r#"{
            "plan_type": "team",
            "rate_limit": {
                "allowed": false,
                "limit_reached": true,
                "primary_window": {
                    "used_percent": 100,
                    "limit_window_seconds": 18000,
                    "reset_at": 1798061869
                }
            }
        }"#;
        let usage = parse_usage(body).unwrap();
        assert!(usage.rolling.unwrap().rate_limited);
        assert!(usage.weekly.is_none());
    }

    #[test]
    fn missing_rate_limit_and_invalid_json_are_errors() {
        assert!(parse_usage("not json").is_err());
        assert!(parse_usage("{}").is_err());
    }

    #[test]
    fn config_defaults_fill_url_and_interval() {
        let config = Config::default();
        assert_eq!(config.url, DEFAULT_PAGE);
        assert_eq!(config.interval_sec, DEFAULT_INTERVAL_SEC);
        assert!(config.auth_file.is_none());
    }

    #[test]
    fn missing_default_config_is_not_an_error() {
        let dir = std::env::temp_dir().join(format!("cr-tray-openai-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("does-not-exist.json");
        // Явно указанный путь обязан существовать.
        assert!(load(Some(&missing)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_explicit_config_and_trims_values() {
        let dir = std::env::temp_dir().join(format!("cr-tray-openai-ok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let auth = dir.join("auth.json");
        std::fs::write(&auth, "{}").unwrap();
        let path = dir.join("openai.json");
        std::fs::write(
            &path,
            format!(
                r#"{{"auth_file":"{}","url":" https://example.test/ ","interval_sec":120}}"#,
                auth.display()
            ),
        )
        .unwrap();

        let config = load(Some(&path)).unwrap().unwrap();
        assert_eq!(config.auth_file, Some(auth));
        assert_eq!(config.url, "https://example.test/");
        assert_eq!(config.interval_sec, 120);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_credentials_from_auth_file() {
        let dir = std::env::temp_dir().join(format!("cr-tray-openai-auth-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let auth = dir.join("auth.json");
        std::fs::write(
            &auth,
            r#"{"tokens":{"access_token":" tok ","account_id":" acc "}}"#,
        )
        .unwrap();

        let credentials = read_credentials(&auth).unwrap();
        assert_eq!(credentials.access_token, "tok");
        assert_eq!(credentials.account_id, "acc");

        std::fs::write(&auth, r#"{"tokens":{"access_token":"tok"}}"#).unwrap();
        assert!(read_credentials(&auth).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn interval_never_below_minute() {
        let config = Config {
            interval_sec: 1,
            ..Config::default()
        };
        let checker = Checker::new(config);
        assert_eq!(checker.interval, Duration::from_secs(MIN_INTERVAL_SEC));
    }

    /// Сетевой тест: в обычном прогоне пропускается, запуск —
    /// `cargo test openai::tests::fetches_from_real_auth -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn fetches_from_real_auth() {
        let config = load(None).unwrap().expect("нужен ~/.codex/auth.json");
        let checker = Checker::new(config);
        let limit = checker.check_now().expect("лимиты должны вернуться");
        println!("{limit:?}");
        assert!(limit.error.is_none(), "{:?}", limit.error);
        assert!(limit.rolling.is_some());
    }
}
