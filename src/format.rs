//! Форматирование чисел для иконки, тултипа и меню.

/// Строка ящика для меню: `me@mail.ru: 3`, при сбое — `· ошибка`.
pub fn mail_line(mailbox: &crate::state::MailboxCount) -> String {
    match (mailbox.unread, mailbox.error.is_some()) {
        (Some(unread), false) => format!("{}: {unread}", mailbox.name),
        (Some(unread), true) => format!("{}: {unread} · ошибка", mailbox.name),
        (None, true) => format!("{}: — · ошибка", mailbox.name),
        (None, false) => format!("{}: ?", mailbox.name),
    }
}

/// Подпись иконки для OpenCode Go: процент 5-часового лимита, `3%`.
pub fn opencode_icon_label(limit: &crate::state::OpenCodeLimit) -> String {
    match &limit.rolling {
        Some(meter) => format!("{}%", meter.percent.clamp(0.0, 100.0).round() as i64),
        None => "—".into(),
    }
}

fn meter_short(meter: Option<&crate::state::Meter>) -> String {
    match meter {
        Some(meter) => format!("{}%", meter.percent.clamp(0.0, 100.0).round() as i64),
        None => "—".into(),
    }
}

/// Строка OpenCode Go для меню:
/// `OpenCode Go: 5ч 3% · нед 1% · мес 0% · прогноз 96% (3,1%/сут)`.
///
/// Прогноз месячного лимита добавляется, только если известна дата сброса.
pub fn opencode_line(limit: &crate::state::OpenCodeLimit, now: jiff::Timestamp) -> String {
    let mut line = format!(
        "OpenCode Go: 5ч {} · нед {} · мес {}",
        meter_short(limit.rolling.as_ref()),
        meter_short(limit.weekly.as_ref()),
        meter_short(limit.monthly.as_ref()),
    );
    if let Some(pace) = crate::state::monthly_pace(limit.monthly.as_ref(), now) {
        line.push_str(&format!(
            " · прогноз {}% ({}%/сут)",
            pace.projected_percent.max(0.0).round() as i64,
            decimal_comma(pace.average_per_day.max(0.0), 1),
        ));
    }
    let rate_limited = [&limit.rolling, &limit.weekly, &limit.monthly]
        .into_iter()
        .flatten()
        .any(|meter| meter.rate_limited);
    if rate_limited {
        line.push_str(" · лимит");
    }
    if limit.error.is_some() {
        line.push_str(" · ошибка");
    }
    line
}

fn decimal_comma(value: f64, precision: usize) -> String {
    format!("{value:.precision$}").replace('.', ",")
}

/// Строка OpenAI для меню: `OpenAI: 5ч 16% · нед 71%`.
pub fn openai_line(limit: &crate::state::OpenAILimit) -> String {
    let mut line = format!(
        "OpenAI: 5ч {} · нед {}",
        meter_short(limit.rolling.as_ref()),
        meter_short(limit.weekly.as_ref()),
    );
    let rate_limited = [&limit.rolling, &limit.weekly]
        .into_iter()
        .flatten()
        .any(|meter| meter.rate_limited);
    if rate_limited {
        line.push_str(" · лимит");
    }
    if limit.error.is_some() {
        line.push_str(" · ошибка");
    }
    line
}

/// Строка времени сброса лимитов OpenAI для меню:
/// `Сброс: 5ч 24.12 00:37 · нед 27.12 11:09`.
pub fn openai_reset_line(limit: &crate::state::OpenAILimit) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(at) = limit
        .rolling
        .as_ref()
        .and_then(|meter| meter.resets_at.as_ref())
    {
        parts.push(format!("5ч {at}"));
    }
    if let Some(at) = limit
        .weekly
        .as_ref()
        .and_then(|meter| meter.resets_at.as_ref())
    {
        parts.push(format!("нед {at}"));
    }
    if parts.is_empty() {
        None
    } else {
        Some(format!("Сброс: {}", parts.join(" · ")))
    }
}

/// Строка пикового тарифа для меню:
/// `Тариф: ×2 до 07:00` или `Тариф: обычный · ×2 с пн 04:00`.
pub fn tariff_line(status: &crate::state::PeakStatus) -> String {
    if let (Some(factor), Some(until)) = (status.active_factor, &status.active_until) {
        return format!("Тариф: ×{} до {until}", factor_label(factor));
    }
    if let (Some(factor), Some(start)) = (status.next_factor, &status.next_start) {
        return format!("Тариф: обычный · ×{} с {start}", factor_label(factor));
    }
    "Тариф: обычный".into()
}

fn factor_label(factor: f64) -> String {
    if factor.fract() == 0.0 {
        format!("{}", factor as i64)
    } else {
        format!("{factor}").replace('.', ",")
    }
}

/// Строка метра для тултипа и `--once`: `5ч: 3% · сброс 20.12 21:36`.
pub fn meter_line(name: &str, meter: Option<&crate::state::Meter>) -> String {
    match meter {
        Some(meter) => {
            let mut line = format!(
                "{name}: {}%",
                meter.percent.clamp(0.0, 100.0).round() as i64
            );
            if meter.rate_limited {
                line.push_str(" · лимит исчерпан");
            }
            if let Some(at) = &meter.resets_at {
                line.push_str(&format!(" · сброс {at}"));
            }
            line
        }
        None => format!("{name}: —"),
    }
}

/// Многострочный текстовый отчёт для `--once` и журнала.
pub fn report(s: &crate::state::Snapshot) -> String {
    let mut out = String::from("OpenCode Go:");
    match &s.opencode {
        Some(oc) => {
            out.push_str(&format!("\n  {}", meter_line("5ч", oc.rolling.as_ref())));
            out.push_str(&format!("\n  {}", meter_line("Нед", oc.weekly.as_ref())));
            out.push_str(&format!("\n  {}", meter_line("Мес", oc.monthly.as_ref())));
            out.push_str(&format!("\n  Обновлено: {}", oc.updated));
            if let Some(err) = &oc.error {
                out.push_str(&format!("\n  Ошибка:    {err}"));
            }
        }
        None => out.push_str("\n  лимиты не настроены"),
    }
    if let Some(oa) = &s.openai {
        out.push_str("\nOpenAI:");
        out.push_str(&format!("\n  {}", meter_line("5ч", oa.rolling.as_ref())));
        out.push_str(&format!("\n  {}", meter_line("Нед", oa.weekly.as_ref())));
        out.push_str(&format!("\n  Обновлено: {}", oa.updated));
        if let Some(err) = &oa.error {
            out.push_str(&format!("\n  Ошибка:    {err}"));
        }
    }
    if !s.mailboxes.is_empty() {
        out.push_str("\n  Почта:");
        for mailbox in &s.mailboxes {
            out.push_str(&format!("\n    {}", mail_line(mailbox)));
            if let Some(err) = &mailbox.error {
                out.push_str(&format!(" ({err})"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mail_lines_show_counts_and_errors() {
        use crate::state::MailboxCount;
        let ok = MailboxCount {
            name: "me@mail.ru".into(),
            unread: Some(3),
            error: None,
            url: None,
        };
        assert_eq!(mail_line(&ok), "me@mail.ru: 3");

        let stale = MailboxCount {
            name: "Работа".into(),
            unread: Some(12),
            error: Some("таймаут".into()),
            url: None,
        };
        assert_eq!(mail_line(&stale), "Работа: 12 · ошибка");

        let failed = MailboxCount {
            name: "me@yandex.ru".into(),
            unread: None,
            error: Some("неверный пароль".into()),
            url: None,
        };
        assert_eq!(mail_line(&failed), "me@yandex.ru: — · ошибка");
    }

    #[test]
    fn opencode_lines_show_three_meters() {
        use crate::state::{Meter, OpenCodeLimit};
        let meter = |percent: f64| Meter {
            percent,
            rate_limited: false,
            resets_at: Some("20.12 21:36".into()),
            resets_ts: None,
        };
        let oc = OpenCodeLimit {
            rolling: Some(meter(3.0)),
            weekly: Some(meter(1.0)),
            monthly: Some(meter(0.0)),
            model: "deepseek-v4.1-flash".into(),
            multipliers: Vec::new(),
            url: "https://opencode.ai/console/go".into(),
            updated: "16:12".into(),
            error: None,
        };
        let now: jiff::Timestamp = "2026-12-26T13:34:29Z".parse().unwrap();
        assert_eq!(opencode_icon_label(&oc), "3%");
        assert_eq!(
            opencode_line(&oc, now),
            "OpenCode Go: 5ч 3% · нед 1% · мес 0%"
        );
        assert_eq!(
            meter_line("5ч", oc.rolling.as_ref()),
            "5ч: 3% · сброс 20.12 21:36"
        );
    }

    #[test]
    fn opencode_line_appends_monthly_forecast() {
        use crate::state::{Meter, OpenCodeLimit};
        let oc = OpenCodeLimit {
            rolling: Some(Meter {
                percent: 3.0,
                rate_limited: false,
                resets_at: Some("20.12 21:36".into()),
                resets_ts: None,
            }),
            weekly: Some(Meter {
                percent: 1.0,
                rate_limited: false,
                resets_at: Some("21.12 03:00".into()),
                resets_ts: None,
            }),
            monthly: Some(Meter {
                percent: 18.0,
                rate_limited: false,
                resets_at: Some("20.01 16:34".into()),
                resets_ts: Some("2027-01-20T13:34:29Z".parse().unwrap()),
            }),
            model: "deepseek-v4.1-flash".into(),
            multipliers: Vec::new(),
            url: "https://opencode.ai/console/go".into(),
            updated: "16:12".into(),
            error: None,
        };
        let now: jiff::Timestamp = "2026-12-26T13:34:29Z".parse().unwrap();
        assert_eq!(
            opencode_line(&oc, now),
            "OpenCode Go: 5ч 3% · нед 1% · мес 18% · прогноз 93% (3,0%/сут)"
        );
    }

    #[test]
    fn opencode_line_marks_errors_and_exhausted_limit() {
        use crate::state::{Meter, OpenCodeLimit};
        let oc = OpenCodeLimit {
            rolling: Some(Meter {
                percent: 100.0,
                rate_limited: true,
                resets_at: None,
                resets_ts: None,
            }),
            weekly: None,
            monthly: None,
            model: String::new(),
            multipliers: Vec::new(),
            url: String::new(),
            updated: "16:12".into(),
            error: Some("HTTP 401".into()),
        };
        let now: jiff::Timestamp = "2026-12-26T13:34:29Z".parse().unwrap();
        assert_eq!(
            opencode_line(&oc, now),
            "OpenCode Go: 5ч 100% · нед — · мес — · лимит · ошибка"
        );
        assert_eq!(
            meter_line("5ч", oc.rolling.as_ref()),
            "5ч: 100% · лимит исчерпан"
        );
        assert_eq!(meter_line("Нед", None), "Нед: —");

        let empty = OpenCodeLimit {
            rolling: None,
            weekly: None,
            monthly: None,
            model: String::new(),
            multipliers: Vec::new(),
            url: String::new(),
            updated: "—".into(),
            error: Some("сеть".into()),
        };
        assert_eq!(opencode_icon_label(&empty), "—");
    }

    #[test]
    fn tariff_line_shows_active_and_next_window() {
        use crate::state::PeakStatus;
        let active = PeakStatus {
            active_factor: Some(2.0),
            active_until: Some("07:00".into()),
            next_factor: Some(2.0),
            next_start: Some("09:00".into()),
        };
        assert_eq!(tariff_line(&active), "Тариф: ×2 до 07:00");

        let next = PeakStatus {
            active_factor: None,
            active_until: None,
            next_factor: Some(2.0),
            next_start: Some("пн 04:00".into()),
        };
        assert_eq!(tariff_line(&next), "Тариф: обычный · ×2 с пн 04:00");

        let none = PeakStatus {
            active_factor: None,
            active_until: None,
            next_factor: None,
            next_start: None,
        };
        assert_eq!(tariff_line(&none), "Тариф: обычный");
    }

    #[test]
    fn report_lists_opencode_meters() {
        let s = crate::state::Snapshot::demo(crate::state::Status::Ok);
        let text = report(&s);
        assert!(text.contains("OpenCode Go:"), "{text}");
        assert!(text.contains("5ч: 3% · сброс 20.12 21:36"), "{text}");
        assert!(text.contains("Нед: 1% · сброс 21.12 03:00"), "{text}");
        assert!(text.contains("Мес: 0% · сброс 20.01 16:34"), "{text}");
    }

    #[test]
    fn openai_lines_show_two_meters_and_reset() {
        use crate::state::{Meter, OpenAILimit};
        let meter = |percent: f64, resets_at: &str| Meter {
            percent,
            rate_limited: false,
            resets_at: Some(resets_at.into()),
            resets_ts: None,
        };
        let oa = OpenAILimit {
            rolling: Some(meter(16.0, "24.12 00:37")),
            weekly: Some(meter(71.0, "27.12 11:09")),
            plan: "team".into(),
            url: "https://chatgpt.com/codex/settings/usage".into(),
            updated: "16:12".into(),
            error: None,
        };
        assert_eq!(openai_line(&oa), "OpenAI: 5ч 16% · нед 71%");
        assert_eq!(
            openai_reset_line(&oa).as_deref(),
            Some("Сброс: 5ч 24.12 00:37 · нед 27.12 11:09")
        );
    }

    #[test]
    fn openai_line_marks_errors_and_exhausted_limit() {
        use crate::state::{Meter, OpenAILimit};
        let oa = OpenAILimit {
            rolling: Some(Meter {
                percent: 100.0,
                rate_limited: true,
                resets_at: None,
                resets_ts: None,
            }),
            weekly: None,
            plan: String::new(),
            url: String::new(),
            updated: "—".into(),
            error: Some("HTTP 401".into()),
        };
        assert_eq!(openai_line(&oa), "OpenAI: 5ч 100% · нед — · лимит · ошибка");
        assert_eq!(openai_reset_line(&oa), None);
    }

    #[test]
    fn report_lists_openai_meters() {
        let s = crate::state::Snapshot::demo(crate::state::Status::Ok);
        let text = report(&s);
        assert!(text.contains("OpenAI:"), "{text}");
        assert!(text.contains("5ч: 16% · сброс 24.12 00:37"), "{text}");
        assert!(text.contains("Нед: 71% · сброс 27.12 11:09"), "{text}");
    }

    #[test]
    fn report_lists_every_mailbox() {
        let s = crate::state::Snapshot::demo(crate::state::Status::Ok);
        let text = report(&s);
        assert!(text.contains("Почта:"), "{text}");
        assert!(text.contains("me@mail.ru: 3"), "{text}");
        assert!(text.contains("me@yandex.ru: 12"), "{text}");
        assert!(text.contains("Архив: 0"), "{text}");
    }

    #[test]
    fn report_shows_error_line() {
        let s = crate::state::Snapshot::demo(crate::state::Status::Error);
        let text = report(&s);
        assert!(text.contains("Ошибка:"), "{text}");
    }
}
