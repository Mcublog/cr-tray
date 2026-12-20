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

/// Строка OpenCode Go для меню: `OpenCode Go: 5ч 3% · нед 1% · мес 0%`.
pub fn opencode_line(limit: &crate::state::OpenCodeLimit) -> String {
    let mut line = format!(
        "OpenCode Go: 5ч {} · нед {} · мес {}",
        meter_short(limit.rolling.as_ref()),
        meter_short(limit.weekly.as_ref()),
        meter_short(limit.monthly.as_ref()),
    );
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
        };
        let oc = OpenCodeLimit {
            rolling: Some(meter(3.0)),
            weekly: Some(meter(1.0)),
            monthly: Some(meter(0.0)),
            url: "https://opencode.ai/console/go".into(),
            updated: "16:12".into(),
            error: None,
        };
        assert_eq!(opencode_icon_label(&oc), "3%");
        assert_eq!(opencode_line(&oc), "OpenCode Go: 5ч 3% · нед 1% · мес 0%");
        assert_eq!(
            meter_line("5ч", oc.rolling.as_ref()),
            "5ч: 3% · сброс 20.12 21:36"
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
            }),
            weekly: None,
            monthly: None,
            url: String::new(),
            updated: "16:12".into(),
            error: Some("HTTP 401".into()),
        };
        assert_eq!(
            opencode_line(&oc),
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
            url: String::new(),
            updated: "—".into(),
            error: Some("сеть".into()),
        };
        assert_eq!(opencode_icon_label(&empty), "—");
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
