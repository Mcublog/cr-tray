//! Источники снимка состояния.
//!
//! Трей и `--once` работают через трейт [`Source`], поэтому заглушка `Demo`
//! и реальный клиент `ApiSource` взаимозаменяемы без правок UI.

use crate::mail;
use crate::openai;
use crate::opencode;
use crate::state::{Snapshot, Status};

/// Что-то, что умеет отдать текущий снимок состояния.
pub trait Source: Send + Sync {
    fn snapshot(&self) -> Snapshot;

    /// Ручное обновление из меню: по умолчанию то же, что и обычный опрос.
    fn refresh(&self) -> Snapshot {
        self.snapshot()
    }
}

/// Заглушка на фейковых данных.
pub struct Demo {
    pub status: Status,
}

impl Demo {
    pub fn new(status: Status) -> Self {
        Self { status }
    }

    pub fn snapshot_for(&self, status: Status) -> Snapshot {
        Snapshot::demo(status)
    }
}

impl Source for Demo {
    fn snapshot(&self) -> Snapshot {
        self.snapshot_for(self.status)
    }
}

/// Реальные данные: лимиты OpenCode Go, OpenAI и почта.
pub struct ApiSource {
    /// Почта; `None` — функция выключена.
    mail: Option<mail::Checker>,
    /// Лимиты OpenCode Go; `None` — функция выключена.
    opencode: Option<opencode::Checker>,
    /// Личные лимиты OpenAI; `None` — функция выключена.
    openai: Option<openai::Checker>,
}

impl ApiSource {
    pub fn new(
        mail: Option<mail::Checker>,
        opencode: Option<opencode::Checker>,
        openai: Option<openai::Checker>,
    ) -> Self {
        Self {
            mail,
            opencode,
            openai,
        }
    }

    fn snapshot_inner(&self, force: bool) -> Snapshot {
        // Почта опрашивается независимо от лимитов: её ошибка не должна
        // делать иконку расхода красной.
        let mailboxes = self
            .mail
            .as_ref()
            .map(|mail| {
                if force {
                    mail.check_now()
                } else {
                    mail.check()
                }
            })
            .unwrap_or_default();
        // Лимиты OpenCode Go — независимый источник.
        let opencode =
            self.opencode
                .as_ref()
                .and_then(|oc| if force { oc.check_now() } else { oc.check() });
        // Личные лимиты OpenAI — независимый источник.
        let openai = self
            .openai
            .as_ref()
            .and_then(|oa| if force { oa.check_now() } else { oa.check() });

        Snapshot {
            opencode,
            openai,
            mailboxes,
        }
    }
}

impl Source for ApiSource {
    fn snapshot(&self) -> Snapshot {
        self.snapshot_inner(false)
    }

    fn refresh(&self) -> Snapshot {
        self.snapshot_inner(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_source_returns_snapshot() {
        let src = Demo::new(Status::Ok);
        let snap = src.snapshot();
        assert_eq!(snap.status(), Status::Ok);
        assert!(snap.opencode.is_some());
        assert!(snap.openai.is_some());
    }

    #[test]
    fn demo_source_keeps_requested_status() {
        let src = Demo::new(Status::Error);
        let snap = src.snapshot();
        assert_eq!(snap.status(), Status::Error);
        assert!(snap.opencode.unwrap().error.is_some());
    }

    #[test]
    fn demo_source_can_override_status() {
        let src = Demo::new(Status::Ok);
        assert_eq!(src.snapshot_for(Status::Warn).status(), Status::Warn);
    }

    #[test]
    fn demo_source_is_usable_as_trait_object() {
        let src: Box<dyn Source> = Box::new(Demo::new(Status::Ok));
        assert_eq!(src.snapshot().status(), Status::Ok);
    }
}
