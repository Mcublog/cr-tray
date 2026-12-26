//! Лимиты OpenCode Go из официального API.
//!
//! `GET https://opencode.ai/inference/go/v1/usage` с персональным ключом
//! OpenCode отдаёт три метра: `rolling` (5-часовое окно), `weekly` и
//! `monthly`. Значения — доля израсходованного лимита в процентах, поэтому
//! в деньги они не пересчитываются.
//!
//! Ключ задаётся в `~/.config/cr-tray/opencode.json`: полем `key` или через
//! `key_file` (файл с ключом, права 600). Ключ никогда не логируется.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use serde::Deserialize;

use crate::state::{Meter, OpenCodeLimit, PeakRule};

/// Период опроса по умолчанию, секунды.
pub const DEFAULT_INTERVAL_SEC: u64 = 300;

/// Чаще минуты API не опрашиваем.
pub const MIN_INTERVAL_SEC: u64 = 60;

/// Таймаут запроса.
const TIMEOUT: Duration = Duration::from_secs(10);

const USER_AGENT: &str = concat!("cr-tray/", env!("CARGO_PKG_VERSION"));

/// Официальный эндпоинт лимитов OpenCode Go.
const ENDPOINT: &str = "https://opencode.ai/inference/go/v1/usage";

/// Каталог моделей: оттуда берутся пиковые множители стоимости.
const MODELS_ENDPOINT: &str = "https://opencode.ai/inference/go/v1/models";

/// Модель по умолчанию для расчёта пиковых множителей.
const DEFAULT_MODEL: &str = "deepseek-v4.1-flash";

/// Страница консоли по умолчанию: открывается по клику в меню.
const DEFAULT_PAGE: &str = "https://opencode.ai/console/go";

/// Настройки из `opencode.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    /// Персональный ключ OpenCode (`oc_sk_...`); можно задать через `key_file`.
    #[serde(default)]
    pub key: String,
    /// Файл с ключом; читается, только если `key` пуст.
    #[serde(default)]
    pub key_file: Option<PathBuf>,
    /// Модель для пиковых множителей стоимости; по умолчанию DeepSeek 1214.
    #[serde(default = "default_model")]
    pub model: String,
    /// Страница консоли для клика в меню.
    #[serde(default = "default_page")]
    pub url: String,
    /// Период опроса, секунды. Меньше [`MIN_INTERVAL_SEC`] поднимается до минимума.
    #[serde(default = "default_interval")]
    pub interval_sec: u64,
}

fn default_model() -> String {
    DEFAULT_MODEL.to_string()
}

fn default_page() -> String {
    DEFAULT_PAGE.to_string()
}

fn default_interval() -> u64 {
    DEFAULT_INTERVAL_SEC
}

/// Путь к конфигу по умолчанию: `$XDG_CONFIG_HOME/cr-tray/opencode.json`.
pub fn default_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("cr-tray").join("opencode.json"))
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
    config.key = config.key.trim().to_string();
    config.model = config.model.trim().to_string();
    config.url = config.url.trim().to_string();
    if config.model.is_empty() {
        config.model = default_model();
    }
    if config.url.is_empty() {
        config.url = default_page();
    }
    if config.key.is_empty() {
        if let Some(key_file) = &config.key_file {
            let key = fs::read_to_string(key_file)
                .map_err(|e| format!("не удалось прочитать {}: {e}", key_file.display()))?;
            config.key = key.trim().to_string();
        }
    }
    if config.key.is_empty() {
        return Err(format!("{}: пустое поле key", path.display()));
    }
    Ok(Some(config))
}

/// Ответ API: три метра лимитов.
#[derive(Deserialize)]
struct Response {
    usage: UsageJson,
}

#[derive(Deserialize)]
struct UsageJson {
    #[serde(default)]
    rolling: Option<MeterJson>,
    #[serde(default)]
    weekly: Option<MeterJson>,
    #[serde(default)]
    monthly: Option<MeterJson>,
}

#[derive(Deserialize)]
struct MeterJson {
    #[serde(default)]
    status: String,
    #[serde(default)]
    percent: f64,
    #[serde(rename = "resetsAt", default)]
    resets_at: Option<String>,
}

/// Разобранные метры лимитов.
#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    pub rolling: Option<Meter>,
    pub weekly: Option<Meter>,
    pub monthly: Option<Meter>,
}

/// Разбирает ответ `/inference/go/v1/usage`.
pub fn parse_usage(body: &str) -> Result<Usage, String> {
    let response: Response =
        serde_json::from_str(body).map_err(|e| format!("разбор ответа: {e}"))?;
    Ok(Usage {
        rolling: response.usage.rolling.map(parse_meter),
        weekly: response.usage.weekly.map(parse_meter),
        monthly: response.usage.monthly.map(parse_meter),
    })
}

fn parse_meter(meter: MeterJson) -> Meter {
    Meter {
        percent: meter.percent,
        rate_limited: meter.status.eq_ignore_ascii_case("rate-limited"),
        resets_ts: meter
            .resets_at
            .as_deref()
            .and_then(|raw| raw.parse().ok()),
        resets_at: meter.resets_at.as_deref().and_then(format_reset),
    }
}

/// Ответ `/inference/go/v1/models`: нужна только выбранная модель.
#[derive(Deserialize)]
struct ModelsResponse {
    #[serde(default)]
    data: Vec<ModelJson>,
}

#[derive(Deserialize)]
struct ModelJson {
    #[serde(default)]
    id: String,
    #[serde(default)]
    cost: Option<CostJson>,
}

#[derive(Deserialize)]
struct CostJson {
    #[serde(default)]
    multipliers: Vec<MultiplierJson>,
}

#[derive(Deserialize)]
struct MultiplierJson {
    #[serde(default)]
    when: Option<WhenJson>,
    #[serde(default)]
    factor: f64,
}

#[derive(Deserialize)]
struct WhenJson {
    #[serde(default)]
    utc_days: Option<UtcDaysJson>,
    #[serde(default)]
    utc_hours: Option<HoursJson>,
    #[serde(default)]
    any: Vec<WhenJson>,
    #[serde(default)]
    all: Vec<WhenJson>,
}

#[derive(Deserialize)]
struct UtcDaysJson {
    #[serde(rename = "in", default)]
    days: Vec<String>,
}

#[derive(Deserialize)]
struct HoursJson {
    #[serde(default)]
    gte: Option<String>,
    #[serde(default)]
    lt: Option<String>,
}

/// Разбирает пиковые множители выбранной модели из ответа `/v1/models`.
pub fn parse_models(body: &str, model: &str) -> Result<Vec<PeakRule>, String> {
    let response: ModelsResponse =
        serde_json::from_str(body).map_err(|e| format!("разбор каталога моделей: {e}"))?;
    let Some(entry) = response.data.iter().find(|entry| entry.id == model) else {
        return Ok(Vec::new());
    };
    let Some(cost) = &entry.cost else {
        return Ok(Vec::new());
    };
    let mut rules = Vec::new();
    for multiplier in &cost.multipliers {
        if multiplier.factor <= 0.0 {
            continue;
        }
        let Some(when) = &multiplier.when else {
            continue;
        };
        let Some(days) = parse_days(when) else {
            continue;
        };
        let windows = parse_windows(when);
        if windows.is_empty() {
            continue;
        }
        rules.push(PeakRule {
            days,
            windows,
            factor: multiplier.factor,
        });
    }
    Ok(rules)
}

/// Дни недели из `utc_days.in`; `None` — условие некорректно и правило пропускается.
fn parse_days(when: &WhenJson) -> Option<Vec<u8>> {
    let Some(utc_days) = &when.utc_days else {
        return Some(Vec::new());
    };
    if utc_days.days.is_empty() {
        return Some(Vec::new());
    }
    let mut days = Vec::new();
    for day in &utc_days.days {
        let index = match day.to_ascii_lowercase().as_str() {
            "mon" => 0,
            "tue" => 1,
            "wed" => 2,
            "thu" => 3,
            "fri" => 4,
            "sat" => 5,
            "sun" => 6,
            _ => continue,
        };
        if !days.contains(&index) {
            days.push(index);
        }
    }
    (!days.is_empty()).then_some(days)
}

/// Окна в минутах UTC из условий `when` (`any`/`all`/`utc_hours`).
fn parse_windows(when: &WhenJson) -> Vec<(u16, u16)> {
    if !when.any.is_empty() {
        return when.any.iter().flat_map(parse_windows).collect::<Vec<_>>();
    }
    let mut start = None;
    let mut end = None;
    if !when.all.is_empty() {
        for child in &when.all {
            collect_hours(child.utc_hours.as_ref(), &mut start, &mut end);
        }
    }
    collect_hours(when.utc_hours.as_ref(), &mut start, &mut end);
    let start = start.unwrap_or(0);
    let end = end.unwrap_or(1440);
    if start < end {
        vec![(start, end)]
    } else {
        Vec::new()
    }
}

fn collect_hours(hours: Option<&HoursJson>, start: &mut Option<u16>, end: &mut Option<u16>) {
    let Some(hours) = hours else {
        return;
    };
    if let Some(value) = hours.gte.as_deref().and_then(parse_hhmm) {
        *start = Some(start.map_or(value, |current| current.max(value)));
    }
    if let Some(value) = hours.lt.as_deref().and_then(parse_hhmm) {
        *end = Some(end.map_or(value, |current| current.min(value)));
    }
}

fn parse_hhmm(raw: &str) -> Option<u16> {
    let (hours, minutes) = raw.split_once(':')?;
    let hours: u16 = hours.parse().ok()?;
    let minutes: u16 = minutes.parse().ok()?;
    if minutes >= 60 || hours > 24 {
        return None;
    }
    let total = hours * 60 + minutes;
    (total <= 1440).then_some(total)
}

/// `2026-12-20T18:36:01.000Z` → московское `20.12 21:36`.
fn format_reset(raw: &str) -> Option<String> {
    format_reset_in(raw, &moscow_tz())
}

/// Московское время: интерфейс трея показывает время по МСК.
fn moscow_tz() -> TimeZone {
    TimeZone::get("Europe/Moscow").unwrap_or_else(|_| TimeZone::system())
}

fn format_reset_in(raw: &str, tz: &TimeZone) -> Option<String> {
    let ts: jiff::Timestamp = raw.parse().ok()?;
    let zoned = ts.to_zoned(tz.clone());
    Some(zoned.strftime("%d.%m %H:%M").to_string())
}

fn local_time_now() -> String {
    jiff::Timestamp::now()
        .to_zoned(moscow_tz())
        .strftime("%H:%M")
        .to_string()
}

/// Опрашивает API лимитов и кэширует последний результат.
pub struct Checker {
    key: String,
    /// Модель, для которой считаются пиковые множители.
    model: String,
    /// Страница консоли для клика в меню.
    url: String,
    interval: Duration,
    agent: ureq::Agent,
    last: Mutex<Option<(Instant, OpenCodeLimit)>>,
}

impl Checker {
    pub fn new(config: Config) -> Self {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .user_agent(USER_AGENT)
            .build()
            .into();
        Self {
            key: config.key,
            model: config.model,
            url: config.url,
            interval: Duration::from_secs(config.interval_sec.max(MIN_INTERVAL_SEC)),
            agent,
            last: Mutex::new(None),
        }
    }

    /// Лимиты по расписанию: между опросами отдаётся кэш.
    pub fn check(&self) -> Option<OpenCodeLimit> {
        self.check_inner(false)
    }

    /// Принудительный опрос: кэш игнорируется, данные забираются сразу.
    pub fn check_now(&self) -> Option<OpenCodeLimit> {
        self.check_inner(true)
    }

    fn check_inner(&self, force: bool) -> Option<OpenCodeLimit> {
        let previous = self.last.lock().unwrap().clone();
        if let Some((at, value)) = &previous {
            if !force && at.elapsed() < self.interval {
                return Some(value.clone());
            }
        }

        let fresh = match self.fetch_usage() {
            Ok(usage) => {
                let multipliers = match self.fetch_models() {
                    Ok(rules) => rules,
                    Err(e) => {
                        eprintln!("cr-tray: множители OpenCode Go не получены: {e}");
                        previous
                            .as_ref()
                            .map(|(_, value)| value.multipliers.clone())
                            .unwrap_or_default()
                    }
                };
                OpenCodeLimit {
                    rolling: usage.rolling,
                    weekly: usage.weekly,
                    monthly: usage.monthly,
                    model: self.model.clone(),
                    multipliers,
                    url: self.url.clone(),
                    updated: local_time_now(),
                    error: None,
                }
            }
            Err(e) => {
                eprintln!("cr-tray: лимит OpenCode Go не получен: {e}");
                match &previous {
                    // Ошибка не должна прятать последнее удачное значение.
                    Some((_, value)) => OpenCodeLimit {
                        error: Some(e),
                        ..value.clone()
                    },
                    None => OpenCodeLimit {
                        rolling: None,
                        weekly: None,
                        monthly: None,
                        model: self.model.clone(),
                        multipliers: Vec::new(),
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
        let response = self
            .agent
            .get(ENDPOINT)
            .header("Accept", "application/json")
            .header("Authorization", format!("Bearer {}", self.key))
            .call()
            .map_err(transport_error)?;
        let body = response
            .into_body()
            .read_to_string()
            .map_err(|e| format!("сеть: {e}"))?;
        parse_usage(&body)
    }

    fn fetch_models(&self) -> Result<Vec<PeakRule>, String> {
        let response = self
            .agent
            .get(MODELS_ENDPOINT)
            .header("Accept", "application/json")
            .call()
            .map_err(transport_error)?;
        let body = response
            .into_body()
            .read_to_string()
            .map_err(|e| format!("сеть: {e}"))?;
        parse_models(&body, &self.model)
    }
}

/// Текст ошибки запроса: HTTP-код отдельно от сетевых сбоев.
fn transport_error(error: ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(401) => {
            "HTTP 401: ключ OpenCode недействителен или просрочен".into()
        }
        ureq::Error::StatusCode(403) => "HTTP 403: нет активной подписки OpenCode Go".into(),
        ureq::Error::StatusCode(code) => format!("HTTP {code}"),
        other => format!("сеть: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USAGE: &str = include_str!("../tests/fixtures/opencode-usage.json");
    const MODELS: &str = include_str!("../tests/fixtures/opencode-models.json");

    #[test]
    fn parses_three_meters() {
        let usage = parse_usage(USAGE).unwrap();
        let rolling = usage.rolling.expect("rolling");
        assert_eq!(rolling.percent, 3.0);
        assert!(!rolling.rate_limited);
        assert!(rolling.resets_at.is_some());
        assert!(rolling.resets_ts.is_some());
        assert_eq!(usage.weekly.unwrap().percent, 1.0);
        assert_eq!(usage.monthly.unwrap().percent, 0.0);
    }

    #[test]
    fn parses_rate_limited_status() {
        let body = r#"{
            "usage": {
                "rolling": {"status": "rate-limited", "percent": 100, "resetsAt": "2026-12-20T18:36:01.000Z"},
                "weekly": {"status": "ok", "percent": 50, "resetsAt": "2026-12-21T00:00:00.000Z"},
                "monthly": {"status": "ok", "percent": 20, "resetsAt": "2027-01-20T13:34:29.000Z"}
            }
        }"#;
        let usage = parse_usage(body).unwrap();
        let rolling = usage.rolling.unwrap();
        assert!(rolling.rate_limited);
        assert_eq!(rolling.percent, 100.0);
    }

    #[test]
    fn formats_reset_in_local_timezone() {
        let tz = TimeZone::get("Europe/Moscow").unwrap();
        let reset = format_reset_in("2026-12-20T18:36:01.000Z", &tz).unwrap();
        assert_eq!(reset, "20.12 21:36");
    }

    #[test]
    fn invalid_json_is_an_error() {
        assert!(parse_usage("not json").is_err());
        assert!(parse_usage("{}").is_err());
    }

    #[test]
    fn parses_peak_multipliers_for_model() {
        let rules = parse_models(MODELS, "deepseek-v4.1-flash").unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].days, vec![0, 1, 2, 3, 4]);
        assert_eq!(rules[0].windows, vec![(60, 240), (360, 600)]);
        assert_eq!(rules[0].factor, 2.0);
        assert!(parse_models(MODELS, "kimi-k3").unwrap().is_empty());
        assert!(parse_models(MODELS, "unknown-model").unwrap().is_empty());
        assert!(parse_models("not json", "deepseek-v4.1-flash").is_err());
    }

    #[test]
    fn config_defaults_fill_url_and_interval() {
        let config: Config = serde_json::from_str(r#"{"key":"oc_sk_test"}"#).unwrap();
        assert_eq!(config.url, DEFAULT_PAGE);
        assert_eq!(config.model, DEFAULT_MODEL);
        assert_eq!(config.interval_sec, DEFAULT_INTERVAL_SEC);
    }

    #[test]
    fn missing_default_config_is_not_an_error() {
        let dir = std::env::temp_dir().join(format!("cr-tray-opencode-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("does-not-exist.json");
        // Явно указанный путь обязан существовать.
        assert!(load(Some(&missing)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_explicit_config_and_trims_values() {
        let dir = std::env::temp_dir().join(format!("cr-tray-opencode-ok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("opencode.json");
        std::fs::write(
            &path,
            r#"{"key":"  oc_sk_test  ","url":" https://example.test/ "}"#,
        )
        .unwrap();

        let config = load(Some(&path)).unwrap().unwrap();
        assert_eq!(config.key, "oc_sk_test");
        assert_eq!(config.model, DEFAULT_MODEL);
        assert_eq!(config.url, "https://example.test/");
        assert_eq!(config.interval_sec, DEFAULT_INTERVAL_SEC);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_key_from_key_file() {
        let dir =
            std::env::temp_dir().join(format!("cr-tray-opencode-keyfile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let key_path = dir.join("opencode_key");
        std::fs::write(&key_path, "  oc_sk_from_file\n").unwrap();
        let path = dir.join("opencode.json");
        std::fs::write(&path, format!(r#"{{"key_file":"{}"}}"#, key_path.display())).unwrap();

        let config = load(Some(&path)).unwrap().unwrap();
        assert_eq!(config.key, "oc_sk_from_file");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_key_is_an_error() {
        let dir =
            std::env::temp_dir().join(format!("cr-tray-opencode-empty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("opencode.json");
        std::fs::write(&path, r#"{"key":"   "}"#).unwrap();
        assert!(load(Some(&path)).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn interval_never_below_minute() {
        let config = Config {
            key: "oc_sk_test".into(),
            key_file: None,
            model: DEFAULT_MODEL.into(),
            url: DEFAULT_PAGE.into(),
            interval_sec: 1,
        };
        let checker = Checker::new(config);
        assert_eq!(checker.interval, Duration::from_secs(MIN_INTERVAL_SEC));
    }

    /// Сетевой тест: в обычном прогоне пропускается, запуск —
    /// `CR_TEST_OPENCODE_KEY=oc_sk_... cargo test opencode::tests::fetches_from_real_api -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn fetches_from_real_api() {
        let key = std::env::var("CR_TEST_OPENCODE_KEY").expect("нужен CR_TEST_OPENCODE_KEY");
        let config = Config {
            key,
            key_file: None,
            model: DEFAULT_MODEL.into(),
            url: DEFAULT_PAGE.into(),
            interval_sec: DEFAULT_INTERVAL_SEC,
        };
        let checker = Checker::new(config);
        let limit = checker.check_now().expect("лимиты должны вернуться");
        println!("{limit:?}");
        assert!(limit.error.is_none(), "{:?}", limit.error);
        assert!(limit.rolling.is_some());
    }
}
