//! Реализация StatusNotifierItem: иконка, тултип и меню.

use std::process::Command;
use std::sync::mpsc::Sender;

use ksni::menu::{Disposition, StandardItem};
use ksni::{Category, Icon, MenuItem, ToolTip, Tray};

use crate::links::Link;
use crate::poll::Wake;
use crate::state::{peak_status_now, Snapshot};
use crate::{format, icon};

pub struct CrTray {
    pub snap: Snapshot,
    /// Пользовательские ссылки из конфига; пусто — пунктов в меню нет.
    pub links: Vec<Link>,
    /// Будит поток опроса: «Обновить» и «Выход» в меню.
    pub wake: Option<Sender<Wake>>,
}

impl CrTray {
    pub fn new(snap: Snapshot, links: Vec<Link>) -> Self {
        Self {
            snap,
            links,
            wake: None,
        }
    }
}

fn info<T>(label: String) -> MenuItem<T> {
    StandardItem {
        label,
        enabled: false,
        ..Default::default()
    }
    .into()
}

impl Tray for CrTray {
    // Левый клик по иконке открывает меню: на Wayland Activate приходит не всегда.
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "cr-tray".into()
    }

    fn title(&self) -> String {
        "OpenCode Go".into()
    }

    fn category(&self) -> Category {
        Category::ApplicationStatus
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        icon::icons(&self.snap)
    }

    fn tool_tip(&self) -> ToolTip {
        let s = &self.snap;
        let mut description = match &s.opencode {
            Some(oc) => format!(
                "{}<br/>{}<br/>{}<br/>Обновлено: {}",
                format::meter_line("5ч", oc.rolling.as_ref()),
                format::meter_line("Нед", oc.weekly.as_ref()),
                format::meter_line("Мес", oc.monthly.as_ref()),
                oc.updated,
            ),
            None => "Лимиты не настроены".to_string(),
        };
        if !s.mailboxes.is_empty() {
            description.push_str("<br/><br/><b>Почта</b>");
            for mailbox in &s.mailboxes {
                description.push_str(&format!("<br/>{}", format::mail_line(mailbox)));
                if let Some(err) = &mailbox.error {
                    description.push_str(&format!(" ({err})"));
                }
            }
        }
        if let Some(err) = s.opencode.as_ref().and_then(|oc| oc.error.as_ref()) {
            description.push_str(&format!("<br/><b>Ошибка:</b> {err}"));
        }

        let title = match &s.opencode {
            Some(oc) => format!("OpenCode Go · 5ч {}", format::opencode_icon_label(oc)),
            None => "OpenCode Go".into(),
        };
        ToolTip {
            title,
            description,
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let s = &self.snap;
        let mut items = Vec::new();
        if let Some(oc) = &s.opencode {
            let url = oc.url.clone();
            items.push(
                StandardItem {
                    label: format::opencode_line(oc, jiff::Timestamp::now()),
                    activate: Box::new(move |_: &mut CrTray| {
                        let _ = Command::new("xdg-open").arg(&url).spawn();
                    }),
                    ..Default::default()
                }
                .into(),
            );
            items.push(
                StandardItem {
                    label: format!("Обновлено: {} · {}", oc.updated, s.status().label()),
                    activate: Box::new(|tray: &mut CrTray| {
                        if let Some(tx) = &tray.wake {
                            // Ручное обновление: все источники опрашиваются сразу.
                            let _ = tx.send(Wake::Refresh);
                        }
                    }),
                    ..Default::default()
                }
                .into(),
            );
            if let Some(status) = peak_status_now(oc) {
                items.push(info(format::tariff_line(&status)));
            }
        } else {
            items.push(info("OpenCode Go: лимиты не настроены".into()));
        }

        // OpenAI показывается только в меню; иконка и тултип остаются за
        // OpenCode Go.
        if let Some(oa) = &s.openai {
            items.push(MenuItem::Separator);
            let url = oa.url.clone();
            items.push(
                StandardItem {
                    label: format::openai_line(oa),
                    activate: Box::new(move |_: &mut CrTray| {
                        let _ = Command::new("xdg-open").arg(&url).spawn();
                    }),
                    ..Default::default()
                }
                .into(),
            );
            if let Some(line) = format::openai_reset_line(oa) {
                items.push(info(line));
            }
            if let Some(err) = &oa.error {
                items.push(info(format!("OpenAI: {err}")));
            }
        }

        if !s.mailboxes.is_empty() {
            items.push(MenuItem::Separator);
            for mailbox in &s.mailboxes {
                let label = format::mail_line(mailbox);
                match &mailbox.url {
                    Some(url) => {
                        let url = url.clone();
                        items.push(
                            StandardItem {
                                label,
                                activate: Box::new(move |_: &mut CrTray| {
                                    let _ = Command::new("xdg-open").arg(&url).spawn();
                                }),
                                ..Default::default()
                            }
                            .into(),
                        );
                    }
                    None => items.push(info(label)),
                }
            }
        }

        // Пользовательские ссылки: только имена, без общего заголовка.
        if !self.links.is_empty() {
            items.push(MenuItem::Separator);
            for link in &self.links {
                let url = link.url.clone();
                items.push(
                    StandardItem {
                        label: link.name.clone(),
                        activate: Box::new(move |_: &mut CrTray| {
                            let _ = Command::new("xdg-open").arg(&url).spawn();
                        }),
                        ..Default::default()
                    }
                    .into(),
                );
            }
        }

        items.push(MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Выход".into(),
                disposition: Disposition::Informative,
                activate: Box::new(|tray: &mut CrTray| match &tray.wake {
                    // Штатный выход: main вернётся из poll::run и снимет лок-файл.
                    // Небольшая задержка, чтобы ksni успел ответить на вызов меню.
                    Some(tx) => {
                        let tx = tx.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(std::time::Duration::from_millis(300));
                            let _ = tx.send(Wake::Quit);
                        });
                    }
                    None => std::process::exit(0),
                }),
                ..Default::default()
            }
            .into(),
        );
        items.shrink_to_fit();
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::Link;
    use crate::state::{Snapshot, Status};

    fn labels(tray: &CrTray) -> Vec<String> {
        tray.menu()
            .into_iter()
            .filter_map(|item| match item {
                MenuItem::Standard(item) => Some(item.label),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn menu_shows_opencode_limit() {
        let snap = Snapshot::demo(Status::Ok);
        let tray = CrTray::new(snap, Vec::new());
        let labels = labels(&tray);
        assert!(
            labels
                .iter()
                .any(|l| l.starts_with("OpenCode Go: 5ч 3% · нед 1% · мес 0%")),
            "{labels:?}"
        );
        assert!(
            labels
                .iter()
                .any(|l| l.starts_with("OpenCode Go") && l.contains(" · прогноз ")),
            "{labels:?}"
        );
        assert_eq!(tray.title(), "OpenCode Go");
    }

    #[test]
    fn menu_shows_tariff_line() {
        let snap = Snapshot::demo(Status::Ok);
        let tray = CrTray::new(snap, Vec::new());
        let labels = labels(&tray);
        assert!(labels.iter().any(|l| l.starts_with("Тариф:")), "{labels:?}");
    }

    #[test]
    fn menu_without_opencode_explains_that_it_is_not_configured() {
        let mut snap = Snapshot::demo(Status::Ok);
        snap.opencode = None;
        let tray = CrTray::new(snap, Vec::new());
        let labels = labels(&tray);
        assert!(
            labels
                .iter()
                .any(|l| l == "OpenCode Go: лимиты не настроены"),
            "{labels:?}"
        );
    }

    #[test]
    fn tooltip_uses_opencode_limit() {
        let snap = Snapshot::demo(Status::Ok);
        let tray = CrTray::new(snap, Vec::new());
        let tip = tray.tool_tip();
        assert_eq!(tip.title, "OpenCode Go · 5ч 3%");
        assert!(
            tip.description.contains("5ч: 3% · сброс 20.12 21:36"),
            "{}",
            tip.description
        );
        assert!(tip.description.contains("Нед: 1%"), "{}", tip.description);
        assert!(
            !tip.description.contains("CloseRouter"),
            "{}",
            tip.description
        );
        assert!(
            !tip.description.contains("Лимит LLM"),
            "{}",
            tip.description
        );
    }

    #[test]
    fn menu_shows_openai_limit_but_tooltip_does_not() {
        let snap = Snapshot::demo(Status::Ok);
        let tray = CrTray::new(snap, Vec::new());
        let labels = labels(&tray);
        assert!(
            labels.iter().any(|l| l == "OpenAI: 5ч 16% · нед 71%"),
            "{labels:?}"
        );
        assert!(
            labels
                .iter()
                .any(|l| l == "Сброс: 5ч 24.12 00:37 · нед 27.12 11:09"),
            "{labels:?}"
        );
        let tip = tray.tool_tip();
        assert_eq!(tip.title, "OpenCode Go · 5ч 3%");
        assert!(!tip.description.contains("OpenAI"), "{}", tip.description);
        assert!(!tip.description.contains("16%"), "{}", tip.description);
    }

    #[test]
    fn menu_hides_openai_when_not_configured() {
        let mut snap = Snapshot::demo(Status::Ok);
        snap.openai = None;
        let tray = CrTray::new(snap, Vec::new());
        let labels = labels(&tray);
        assert!(
            !labels.iter().any(|l| l.starts_with("OpenAI")),
            "{labels:?}"
        );
    }

    #[test]
    fn menu_shows_openai_error_details() {
        let snap = Snapshot::demo(Status::Error);
        let tray = CrTray::new(snap, Vec::new());
        let labels = labels(&tray);
        assert!(
            labels
                .iter()
                .any(|l| l == "OpenAI: 5ч 16% · нед 71% · ошибка"),
            "{labels:?}"
        );
        assert!(
            labels
                .iter()
                .any(|l| l.starts_with("OpenAI: токен Codex истёк")),
            "{labels:?}"
        );
    }

    #[test]
    fn opencode_line_goes_before_user_links() {
        let snap = Snapshot::demo(Status::Ok);
        let links = vec![Link {
            name: "Дашборд".into(),
            url: "https://example.test".into(),
        }];
        let tray = CrTray::new(snap, links);
        let labels = labels(&tray);
        let oc = labels.iter().position(|l| l.starts_with("OpenCode Go"));
        let link = labels.iter().position(|l| l == "Дашборд");
        assert!(oc.is_some() && link.is_some(), "{labels:?}");
        assert!(oc < link, "{labels:?}");
    }
}
