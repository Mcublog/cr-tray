//! Реализация StatusNotifierItem: иконка, тултип и меню.

use std::process::Command;
use std::sync::mpsc::Sender;

use ksni::menu::{Disposition, StandardItem};
use ksni::{Category, Icon, MenuItem, ToolTip, Tray};

use crate::links::Link;
use crate::poll::Wake;
use crate::{format, icon, state::Snapshot};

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
        "CloseRouter".into()
    }

    fn category(&self) -> Category {
        Category::ApplicationStatus
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        icon::icons(&self.snap)
    }

    fn tool_tip(&self) -> ToolTip {
        let s = &self.snap;
        let mut description = format!(
            "Сегодня: {} ₽ ({})<br/>\
             {} · {}<br/>\
             Баланс: {} ₽ ({})<br/>\
             Курс оплаты: {}<br/>\
             Курс ЦБ: {}<br/>\
             Обновлено: {}",
            format::rub(s.spent_rub),
            format::usd(s.spent_usd),
            format::plural_ru(s.requests, "запрос", "запроса", "запросов"),
            format::tokens(s.tokens),
            format::rub(s.balance_rub),
            format::usd_short(s.balance_usd),
            format::pay_rate(s.pay_rate, s.pay_markup),
            format::cbr_rate(s.rate, &s.rate_date),
            s.updated,
        );
        if !s.mailboxes.is_empty() {
            description.push_str("<br/><br/><b>Почта</b>");
            for mailbox in &s.mailboxes {
                description.push_str(&format!("<br/>{}", format::mail_line(mailbox)));
                if let Some(err) = &mailbox.error {
                    description.push_str(&format!(" ({err})"));
                }
            }
        }
        if let Some(err) = &s.error {
            description.push_str(&format!("<br/><b>Ошибка:</b> {err}"));
        }

        ToolTip {
            title: format!("CloseRouter · {} ₽ за сегодня", format::rub(s.spent_rub)),
            description,
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let s = &self.snap;
        let mut items = vec![
            StandardItem {
                label: format!(
                    "Сегодня: {} ₽ ({})",
                    format::rub(s.spent_rub),
                    format::usd(s.spent_usd)
                ),
                activate: Box::new(|_: &mut CrTray| {
                    let _ = Command::new("xdg-open")
                        .arg("https://closerouter.dev/usage")
                        .spawn();
                }),
                ..Default::default()
            }
            .into(),
            // Запросы и токены скрыты из меню: остаются в тултипе.
            info(format!(
                "{} · {}",
                format::plural_ru(s.requests, "запрос", "запроса", "запросов"),
                format::tokens(s.tokens)
            )),
            info(format!(
                "Баланс: {} ₽ ({})",
                format::rub(s.balance_rub),
                format::usd_short(s.balance_usd)
            )),
            // Курсы скрыты из меню: остаются в тултипе и --once.
            info(format!(
                "Курс оплаты: {}",
                format::pay_rate(s.pay_rate, s.pay_markup)
            )),
            info(if s.rate > 0.0 {
                format!("Курс ЦБ: {} · {}", format::num(s.rate, 4), s.rate_date)
            } else {
                "Курс ЦБ: —".to_string()
            }),
            StandardItem {
                label: format!("Обновлено: {} · {}", s.updated, s.status.label()),
                activate: Box::new(|tray: &mut CrTray| {
                    if let Some(tx) = &tray.wake {
                        // Ручное обновление: биллинг и почта опрашиваются сразу.
                        let _ = tx.send(Wake::Refresh);
                    }
                }),
                ..Default::default()
            }
            .into(),
        ];

        // items.push(MenuItem::Separator);
        // items.push(
        //     StandardItem {
        //         label: "Обновить".into(),
        //         activate: Box::new(|tray: &mut CrTray| {
        //             if let Some(tx) = &tray.wake {
        //                 // Поток опроса проснётся сразу и заберёт свежие данные.
        //                 let _ = tx.send(Wake::Refresh);
        //             }
        //         }),
        //         ..Default::default()
        //     }
        //     .into(),
        // );
        // items.push(
        //     StandardItem {
        //         label: "Открыть дашборд".into(),
        //         activate: Box::new(|_: &mut CrTray| {
        //             let _ = Command::new("xdg-open")
        //                 .arg("https://closerouter.dev/usage")
        //                 .spawn();
        //         }),
        //         ..Default::default()
        //     }
        //     .into(),
        // );

        if !s.mailboxes.is_empty() {
            items.push(MenuItem::Separator);
            // Заголовок «Почта» скрыт, строки ящиков остаются.
            // items.push(info("Почта".to_string()));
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

        // Личный лимит LLM: клик открывает панель CSI. Единицы — не деньги.
        if let Some(llm) = &s.llm {
            items.push(MenuItem::Separator);
            let url = llm.url.clone();
            items.push(
                StandardItem {
                    label: format::llm_line(llm),
                    activate: Box::new(move |_: &mut CrTray| {
                        let _ = Command::new("xdg-open").arg(&url).spawn();
                    }),
                    ..Default::default()
                }
                .into(),
            );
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
    use crate::state::{LlmLimit, Snapshot, Status};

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
    fn menu_shows_llm_limit_with_page_url() {
        let snap = Snapshot::demo_with(Status::Ok, None, 12.0);
        let tray = CrTray::new(snap, Vec::new());
        let labels = labels(&tray);
        assert!(
            labels.iter().any(|l| l == "Лимит LLM: 0,40 из 60 (0,7%)"),
            "{labels:?}"
        );
    }

    #[test]
    fn menu_has_no_llm_line_without_config() {
        let mut snap = Snapshot::demo_with(Status::Ok, None, 12.0);
        snap.llm = None;
        let tray = CrTray::new(snap, Vec::new());
        assert!(!labels(&tray).iter().any(|l| l.starts_with("Лимит LLM")));
    }

    #[test]
    fn llm_line_keeps_page_url_even_on_error() {
        let mut snap = Snapshot::demo_with(Status::Ok, None, 12.0);
        snap.llm = Some(LlmLimit {
            used: Some(1.0),
            limit: 60.0,
            url: "http://webapps.crystals.ru/llm-usage/".into(),
            error: Some("HTTP 502".into()),
        });
        let tray = CrTray::new(snap, Vec::new());
        // Клик по строке с ошибкой всё равно должен открывать панель.
        let llm = tray.snap.llm.as_ref().unwrap();
        assert_eq!(llm.url, "http://webapps.crystals.ru/llm-usage/");
        assert!(labels(&tray)
            .iter()
            .any(|l| l == "Лимит LLM: 1,00 из 60 (1,7%) · ошибка"));
    }

    #[test]
    fn llm_line_goes_before_user_links() {
        let snap = Snapshot::demo_with(Status::Ok, None, 12.0);
        let links = vec![Link {
            name: "Дашборд".into(),
            url: "https://example.test".into(),
        }];
        let tray = CrTray::new(snap, links);
        let labels = labels(&tray);
        let llm = labels.iter().position(|l| l.starts_with("Лимит LLM"));
        let link = labels.iter().position(|l| l == "Дашборд");
        assert!(llm.is_some() && link.is_some(), "{labels:?}");
        assert!(llm < link, "{labels:?}");
    }
}
