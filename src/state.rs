use std::fmt;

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

/// Один метр лимита OpenCode Go.
#[derive(Debug, Clone, PartialEq)]
pub struct Meter {
    /// Израсходовано, проценты 0..100.
    pub percent: f64,
    /// Лимит исчерпан (`status: rate-limited`).
    pub rate_limited: bool,
    /// Локальное время сброса, `20.12 21:36`.
    pub resets_at: Option<String>,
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
    /// Страница консоли: открывается по клику в меню.
    pub url: String,
    /// Локальное время последнего успешного опроса.
    pub updated: String,
    /// Ошибка последнего опроса; показывается последнее удачное значение.
    pub error: Option<String>,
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
    /// Непрочитанные письма по всем настроенным ящикам.
    pub mailboxes: Vec<MailboxCount>,
}

impl Snapshot {
    /// Демонстрационный снимок для `--demo`.
    pub fn demo(status: Status) -> Self {
        Self {
            opencode: Some(demo_opencode(status)),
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
    let meter = |percent: f64, resets_at: &str| Meter {
        percent,
        rate_limited: percent >= 100.0,
        resets_at: Some(resets_at.into()),
    };
    OpenCodeLimit {
        rolling: Some(meter(rolling, "20.12 21:36")),
        weekly: Some(meter(weekly, "21.12 03:00")),
        monthly: Some(meter(monthly, "20.01 16:34")),
        url: "https://opencode.ai/console/go".into(),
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
    fn empty_snapshot_has_no_opencode_limit() {
        let s = Snapshot {
            opencode: None,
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
            }),
            weekly: None,
            monthly: None,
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
