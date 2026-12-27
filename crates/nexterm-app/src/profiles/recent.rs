//! Shared across windows. Keep only successful connections to saved IDs.
//! Use a single serialized writer so a late login cannot undo a clear.
use super::*;
use nexterm_session::settings::{Settings, Store};
use serde::{Deserialize, Serialize};
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Recent {
    pub ids: Vec<ProfileId>,
}
impl Global for Recent {}
impl Settings for Recent {
    const FILE: &'static str = "recent.toml";
    fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            self.ids.len() <= 32 && self.ids.iter().all(|id| !id.is_nil()),
            i18n::t("最近会话记录无效")
        );
        Ok(())
    }
}

impl Workspace {
    pub(crate) fn update_recents(&mut self, id: Option<ProfileId>, cx: &mut Context<Self>) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        static WRITER: Mutex<()> = Mutex::new(());
        let Some(directory) = self.directory.clone() else {
            return;
        };
        let mut data = cx.try_global::<Recent>().cloned().unwrap_or_default();
        if let Some(key) = id {
            data.ids.retain(|item| *item != key);
            data.ids.insert(0, key);
            data.ids.truncate(32);
        } else {
            data.ids.clear();
        }
        cx.set_global(data.clone());
        let revision = NEXT.fetch_add(1, Ordering::SeqCst) + 1;
        let task = self.runtime.spawn_blocking(move || -> Result<()> {
            let _lock = WRITER.lock().unwrap_or_else(|err| err.into_inner());
            if NEXT.load(Ordering::SeqCst) == revision {
                Store::<Recent>::load(&directory)?.save(&directory, data)?;
            }
            Ok(())
        });
        cx.spawn(async move |ui, cx| {
            if !matches!(task.await, Ok(Ok(()))) {
                let _ = ui.update(cx, |ui, cx| {
                    ui.profiles.error = Some(Issue::general(i18n::t(
                        "最近会话未写入磁盘，请检查配置目录",
                    )));
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }
}
