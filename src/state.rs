use std::fmt;

use jiff::tz::TimeZone;

/// Состояние трея, влияет на цвет иконки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Всё в порядке.
    Ok,
    /// Лимит почти исчерпан.
    Warn,
    /// Лимит исчерпан или ошибка обновления.
    Error,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Ok => "норма",
            Status::Warn => "мало осталось",
            Status::Error => "ошибка обновления",
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Непрочитанные письма в одном ящике.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailboxCount {
    /// Подпись ящика: имя из конфига или email.
    pub name: String,
    /// Непрочитанных писем; `None` — получить не удалось.
    pub unread: Option<u64>,
    /// Ошибка опроса ящика, если была.
    pub error: Option<String>,
    /// Куда переходить по клику в меню.
    pub url: Option<String>,
}

/// Один метр лимита (OpenCode Go, OpenAI).
#[derive(Debug, Clone, PartialEq)]
pub struct Meter {
    /// Израсходовано, проценты 0..100.
    pub percent: f64,
    /// Лимит исчерпан (`status: rate-limited`).
    pub rate_limited: bool,
    /// Локальное время сброса, `20.12 21:36`.
    pub resets_at: Option<String>,
    /// Момент сброса в UTC; нужен для прогноза месячного лимита.
    pub resets_ts: Option<jiff::Timestamp>,
}

/// Прогноз месячного лимита OpenCode Go при текущем темпе.
#[derive(Debug, Clone, PartialEq)]
pub struct MonthlyPace {
    /// Ожидаемый расход лимита к сбросу, проценты (может быть больше 100).
    pub projected_percent: f64,
    /// Средний расход в сутки, проценты.
    pub average_per_day: f64,
}

/// Пиковое окно множителя стоимости модели (время в UTC).
#[derive(Debug, Clone, PartialEq)]
pub struct PeakRule {
    /// Дни недели UTC: 0 — понедельник, 6 — воскресенье; пусто — все дни.
    pub days: Vec<u8>,
    /// Окна в минутах от полуночи UTC: начало включительно, конец исключительно.
    pub windows: Vec<(u16, u16)>,
    /// Множитель стоимости, например `2`.
    pub factor: f64,
}

/// Состояние пикового тарифа на текущий момент.
#[derive(Debug, Clone, PartialEq)]
pub struct PeakStatus {
    /// Действующий множитель, если сейчас пиковое окно.
    pub active_factor: Option<f64>,
    /// Локальное время конца текущего пикового окна, `07:00`.
    pub active_until: Option<String>,
    /// Множитель следующего пикового окна.
    pub next_factor: Option<f64>,
    /// Локальное начало следующего окна: `09:00` или `пн 04:00`.
    pub next_start: Option<String>,
}

/// Лимиты OpenCode Go: 5-часовой, недельный и месячный.
///
/// Значения — проценты израсходованного лимита, а не деньги.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeLimit {
    /// 5-часовое окно.
    pub rolling: Option<Meter>,
    /// Недельный лимит.
    pub weekly: Option<Meter>,
    /// Месячный лимит.
    pub monthly: Option<Meter>,
    /// Модель, для которой считаются пиковые множители.
    pub model: String,
    /// Пиковые окна стоимости модели из `/v1/models`.
    pub multipliers: Vec<PeakRule>,
    /// Страница консоли: открывается по клику в меню.
    pub url: String,
    /// Локальное время последнего успешного опроса.
    pub updated: String,
    /// Ошибка последнего опроса; показывается последнее удачное значение.
    pub error: Option<String>,
}

/// Личные лимиты OpenAI (ChatGPT Business / Codex): 5-часовой и недельный.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenAILimit {
    /// 5-часовое окно.
    pub rolling: Option<Meter>,
    /// Недельное окно.
    pub weekly: Option<Meter>,
    /// Тариф из ответа, например `team`.
    pub plan: String,
    /// Страница лимитов: открывается по клику в меню.
    pub url: String,
    /// Локальное время последнего успешного опроса.
    pub updated: String,
    /// Ошибка последнего опроса; показывается последнее удачное значение.
    pub error: Option<String>,
}

/// Пиковый тариф на момент `now` в таймзоне `tz`; `None`, если множителей нет.
pub fn peak_status(
    limit: &OpenCodeLimit,
    now: jiff::Timestamp,
    tz: &TimeZone,
) -> Option<PeakStatus> {
    if limit.multipliers.is_empty() {
        return None;
    }
    let utc = now.to_zoned(TimeZone::UTC);
    let dow = utc
        .strftime("%u")
        .to_string()
        .parse::<u8>()
        .ok()?
        .checked_sub(1)?;
    let hour = utc.strftime("%H").to_string().parse::<u16>().ok()?;
    let minute = utc.strftime("%M").to_string().parse::<u16>().ok()?;
    let now_min = hour * 60 + minute;

    let mut active_factor = None;
    let mut active_until = None;
    let mut next: Option<(u32, f64)> = None;

    for rule in &limit.multipliers {
        for day_offset in 0..=7u8 {
            let day = (dow + day_offset) % 7;
            if !rule.days.is_empty() && !rule.days.contains(&day) {
                continue;
            }
            for &(start, end) in &rule.windows {
                if start >= end {
                    continue;
                }
                if day_offset == 0 && now_min >= start && now_min < end {
                    active_factor = Some(rule.factor);
                    active_until = local_time_after(now, tz, (end - now_min) as i64);
                    continue;
                }
                if day_offset == 0 && start <= now_min {
                    continue;
                }
                let delta = day_offset as u32 * 24 * 60 + start as u32 - now_min as u32;
                if delta == 0 {
                    continue;
                }
                if next.is_none_or(|(best, _)| delta < best) {
                    next = Some((delta, rule.factor));
                }
            }
        }
    }

    let (next_factor, next_start) = match next {
        Some((delta, factor)) => {
            let local = now
                .checked_add(jiff::Span::new().minutes(delta as i64))
                .ok()?
                .to_zoned(tz.clone());
            let local_now = now.to_zoned(tz.clone());
            let same_day = local.strftime("%Y-%m-%d").to_string()
                == local_now.strftime("%Y-%m-%d").to_string();
            let time = local.strftime("%H:%M").to_string();
            let label = if same_day {
                time
            } else {
                format!("{} {time}", weekday_ru(&local))
            };
            (Some(factor), Some(label))
        }
        None => (None, None),
    };

    Some(PeakStatus {
        active_factor,
        active_until,
        next_factor,
        next_start,
    })
}

/// Пиковый тариф на текущий момент по московскому времени.
pub fn peak_status_now(limit: &OpenCodeLimit) -> Option<PeakStatus> {
    let tz = TimeZone::get("Europe/Moscow").unwrap_or_else(|_| TimeZone::system());
    peak_status(limit, jiff::Timestamp::now(), &tz)
}

/// Прогноз месячного лимита по проценту и дате сброса.
///
/// Начало периода — тот же день предыдущего месяца по UTC; длительность
/// периода получается календарной (28–31 сутки). Если дата сброса неизвестна
/// или период ещё не начался, прогноза нет.
pub fn monthly_pace(meter: Option<&Meter>, now: jiff::Timestamp) -> Option<MonthlyPace> {
    let meter = meter?;
    let end = meter.resets_ts?;
    let end_utc = end.to_zoned(TimeZone::UTC);
    let start = end_utc
        .checked_sub(jiff::Span::new().months(1))
        .ok()?
        .timestamp();
    let total_secs = end.duration_since(start).as_secs_f64();
    let elapsed_secs = now
        .duration_since(start)
        .as_secs_f64()
        .clamp(0.0, total_secs);
    if total_secs <= 0.0 || elapsed_secs <= 0.0 {
        return None;
    }
    let percent = meter.percent.max(0.0);
    Some(MonthlyPace {
        projected_percent: percent * total_secs / elapsed_secs,
        average_per_day: percent / (elapsed_secs / 86_400.0),
    })
}

fn local_time_after(now: jiff::Timestamp, tz: &TimeZone, minutes: i64) -> Option<String> {
    let local = now
        .checked_add(jiff::Span::new().minutes(minutes))
        .ok()?
        .to_zoned(tz.clone());
    Some(local.strftime("%H:%M").to_string())
}

fn weekday_ru(zoned: &jiff::Zoned) -> &'static str {
    match zoned.strftime("%u").to_string().as_str() {
        "1" => "пн",
        "2" => "вт",
        "3" => "ср",
        "4" => "чт",
        "5" => "пт",
        "6" => "сб",
        _ => "вс",
    }
}

/// Статус иконки по лимитам OpenCode Go: жёлтый, когда осталось меньше 20 %
/// 5-часового лимита (израсходовано больше 80 %), красный — при исчерпанном
/// лимите или ошибке опроса.
pub fn opencode_status(limit: &OpenCodeLimit) -> Status {
    if limit.error.is_some()
        || [&limit.rolling, &limit.weekly, &limit.monthly]
            .into_iter()
            .flatten()
            .any(|meter| meter.rate_limited)
    {
        return Status::Error;
    }
    match &limit.rolling {
        Some(meter) if meter.percent > 80.0 => Status::Warn,
        _ => Status::Ok,
    }
}

/// Снимок состояния, который отображает трей.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// Лимиты OpenCode Go; `None` — функция не настроена.
    pub opencode: Option<OpenCodeLimit>,
    /// Личные лимиты OpenAI; `None` — функция не настроена.
    pub openai: Option<OpenAILimit>,
    /// Непрочитанные письма по всем настроенным ящикам.
    pub mailboxes: Vec<MailboxCount>,
}

impl Snapshot {
    /// Демонстрационный снимок для `--demo`.
    pub fn demo(status: Status) -> Self {
        Self {
            opencode: Some(demo_opencode(status)),
            openai: Some(demo_openai(status)),
            mailboxes: demo_mailboxes(),
        }
    }

    /// Статус иконки: по OpenCode Go, либо норма, если он не настроен.
    pub fn status(&self) -> Status {
        self.opencode
            .as_ref()
            .map(opencode_status)
            .unwrap_or(Status::Ok)
    }

    /// Время последнего обновления для журнала и `--once`.
    pub fn updated(&self) -> &str {
        self.opencode
            .as_ref()
            .map(|limit| limit.updated.as_str())
            .unwrap_or("—")
    }

    /// Всего непрочитанных писем; `None`-ящики не учитываются.
    pub fn unread_total(&self) -> u64 {
        self.mailboxes
            .iter()
            .filter_map(|mailbox| mailbox.unread)
            .fold(0, u64::saturating_add)
    }

    /// Есть ли хоть одно непрочитанное письмо.
    pub fn has_unread(&self) -> bool {
        self.unread_total() > 0
    }
}

/// Демонстрационные ящики: список любой длины, количество не фиксировано.
fn demo_mailboxes() -> Vec<MailboxCount> {
    vec![
        MailboxCount {
            name: "me@mail.ru".into(),
            unread: Some(3),
            error: None,
            url: Some("https://e.mail.ru/inbox/".into()),
        },
        MailboxCount {
            name: "me@yandex.ru".into(),
            unread: Some(12),
            error: None,
            url: Some("https://mail.yandex.ru/".into()),
        },
        MailboxCount {
            name: "Архив".into(),
            unread: Some(0),
            error: None,
            url: None,
        },
    ]
}

/// Демонстрационные лимиты OpenCode Go: под выбранное состояние иконки.
fn demo_opencode(status: Status) -> OpenCodeLimit {
    let (rolling, weekly, monthly, error) = match status {
        Status::Ok => (3.0, 1.0, 0.0, None),
        Status::Warn => (85.0, 40.0, 30.0, None),
        Status::Error => (100.0, 40.0, 30.0, Some("нет связи с opencode.ai".into())),
    };
    let meter = |percent: f64, resets_at: &str, resets_ts: Option<&str>| Meter {
        percent,
        rate_limited: percent >= 100.0,
        resets_at: Some(resets_at.into()),
        resets_ts: resets_ts.and_then(|ts| ts.parse().ok()),
    };
    OpenCodeLimit {
        rolling: Some(meter(rolling, "20.12 21:36", None)),
        weekly: Some(meter(weekly, "21.12 03:00", None)),
        monthly: Some(meter(monthly, "20.01 16:34", Some("2027-01-20T13:34:29Z"))),
        model: "deepseek-v4.1-flash".into(),
        multipliers: vec![PeakRule {
            days: vec![0, 1, 2, 3, 4],
            windows: vec![(60, 240), (360, 600)],
            factor: 2.0,
        }],
        url: "https://opencode.ai/console/go".into(),
        updated: "16:12".into(),
        error,
    }
}

/// Демонстрационные лимиты OpenAI: под выбранное состояние.
fn demo_openai(status: Status) -> OpenAILimit {
    let (rolling, weekly, error) = match status {
        Status::Ok => (16.0, 71.0, None),
        Status::Warn => (85.0, 71.0, None),
        Status::Error => (
            16.0,
            71.0,
            Some("токен Codex истёк — запустите codex или войдите заново".into()),
        ),
    };
    let meter = |percent: f64, resets_at: &str| Meter {
        percent,
        rate_limited: percent >= 100.0,
        resets_at: Some(resets_at.into()),
        resets_ts: None,
    };
    OpenAILimit {
        rolling: Some(meter(rolling, "24.12 00:37")),
        weekly: Some(meter(weekly, "27.12 11:09")),
        plan: "team".into(),
        url: "https://chatgpt.com/codex/settings/usage".into(),
        updated: "16:12".into(),
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_has_opencode_limit() {
        let s = Snapshot::demo(Status::Ok);
        let oc = s.opencode.expect("демо показывает лимиты OpenCode Go");
        assert_eq!(oc.rolling.as_ref().unwrap().percent, 3.0);
        assert!(oc.error.is_none());
        assert_eq!(opencode_status(&oc), Status::Ok);
    }

    #[test]
    fn demo_has_openai_limit() {
        let s = Snapshot::demo(Status::Ok);
        let oa = s.openai.as_ref().expect("демо показывает лимиты OpenAI");
        assert_eq!(oa.rolling.as_ref().unwrap().percent, 16.0);
        assert_eq!(oa.weekly.as_ref().unwrap().percent, 71.0);
        assert!(oa.error.is_none());
        assert_eq!(s.status(), Status::Ok);
    }

    #[test]
    fn empty_snapshot_has_no_opencode_limit() {
        let s = Snapshot {
            opencode: None,
            openai: None,
            mailboxes: Vec::new(),
        };
        assert!(s.opencode.is_none());
        assert_eq!(s.status(), Status::Ok);
    }

    #[test]
    fn opencode_status_turns_yellow_below_20_percent_left() {
        let limit = |percent| OpenCodeLimit {
            rolling: Some(Meter {
                percent,
                rate_limited: false,
                resets_at: None,
                resets_ts: None,
            }),
            weekly: None,
            monthly: None,
            model: String::new(),
            multipliers: Vec::new(),
            url: String::new(),
            updated: String::new(),
            error: None,
        };
        // Осталось 20% — ещё норма; осталось меньше 20% — предупреждение.
        assert_eq!(opencode_status(&limit(80.0)), Status::Ok);
        assert_eq!(opencode_status(&limit(80.1)), Status::Warn);
        assert_eq!(opencode_status(&limit(95.0)), Status::Warn);
    }

    #[test]
    fn opencode_status_is_red_when_rate_limited_or_failed() {
        let mut oc = Snapshot::demo(Status::Ok).opencode.unwrap();
        oc.rolling.as_mut().unwrap().rate_limited = true;
        assert_eq!(opencode_status(&oc), Status::Error);

        let mut oc = Snapshot::demo(Status::Ok).opencode.unwrap();
        oc.error = Some("HTTP 401".into());
        assert_eq!(opencode_status(&oc), Status::Error);
    }

    #[test]
    fn peak_status_reports_active_window_in_local_time() {
        let oc = Snapshot::demo(Status::Ok).opencode.unwrap();
        let tz = TimeZone::get("Europe/Moscow").unwrap();
        // Вторник 02:30 UTC = 05:30 МСК, окно 01:00–04:00 UTC ещё идёт.
        let now: jiff::Timestamp = "2026-12-22T02:30:00Z".parse().unwrap();
        let status = peak_status(&oc, now, &tz).unwrap();
        assert_eq!(status.active_factor, Some(2.0));
        assert_eq!(status.active_until.as_deref(), Some("07:00"));
    }

    #[test]
    fn peak_status_reports_next_window_and_weekday() {
        let oc = Snapshot::demo(Status::Ok).opencode.unwrap();
        let tz = TimeZone::get("Europe/Moscow").unwrap();
        // Пятница 12:00 UTC = 15:00 МСК, после обоих окон; следующее — в понедельник.
        let now: jiff::Timestamp = "2026-12-25T12:00:00Z".parse().unwrap();
        let status = peak_status(&oc, now, &tz).unwrap();
        assert_eq!(status.active_factor, None);
        assert_eq!(status.next_factor, Some(2.0));
        assert_eq!(status.next_start.as_deref(), Some("пн 04:00"));
    }

    #[test]
    fn peak_status_is_none_without_multipliers() {
        let mut oc = Snapshot::demo(Status::Ok).opencode.unwrap();
        oc.multipliers.clear();
        let tz = TimeZone::get("Europe/Moscow").unwrap();
        let now: jiff::Timestamp = "2026-12-22T02:30:00Z".parse().unwrap();
        assert!(peak_status(&oc, now, &tz).is_none());
    }

    #[test]
    fn monthly_pace_uses_calendar_month_from_reset() {
        let meter = Meter {
            percent: 18.0,
            rate_limited: false,
            resets_at: Some("20.01 16:34".into()),
            resets_ts: Some("2027-01-20T13:34:29Z".parse().unwrap()),
        };
        // Период 20.12.2026–20.01.2027 — 31 сутки; прошло ровно 6 суток.
        let now: jiff::Timestamp = "2026-12-26T13:34:29Z".parse().unwrap();
        let pace = monthly_pace(Some(&meter), now).unwrap();
        assert!((pace.projected_percent - 93.0).abs() < 1e-9);
        assert!((pace.average_per_day - 3.0).abs() < 1e-9);
    }

    #[test]
    fn monthly_pace_is_none_without_reset_or_before_start() {
        let mut meter = Meter {
            percent: 18.0,
            rate_limited: false,
            resets_at: Some("20.01 16:34".into()),
            resets_ts: Some("2027-01-20T13:34:29Z".parse().unwrap()),
        };
        assert!(monthly_pace(None, jiff::Timestamp::now()).is_none());
        meter.resets_ts = None;
        assert!(monthly_pace(Some(&meter), jiff::Timestamp::now()).is_none());
        meter.resets_ts = Some("2027-01-20T13:34:29Z".parse().unwrap());
        let before_start: jiff::Timestamp = "2026-12-01T00:00:00Z".parse().unwrap();
        assert!(monthly_pace(Some(&meter), before_start).is_none());
    }

    #[test]
    fn unread_total_sums_any_number_of_mailboxes() {
        let mut snapshot = Snapshot::demo(Status::Ok);
        assert_eq!(snapshot.mailboxes.len(), 3);
        assert_eq!(snapshot.unread_total(), 15);
        assert!(snapshot.has_unread());

        snapshot.mailboxes = Vec::new();
        assert_eq!(snapshot.unread_total(), 0);
        assert!(!snapshot.has_unread());
    }
}
