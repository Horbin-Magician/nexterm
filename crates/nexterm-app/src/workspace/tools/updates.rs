//! One opt-in update check per application, never per pane. A download
//! may continue while working. Opening a package is a separate decision.
mod view;
use super::*;
use anyhow::Context as _;
use nexterm_session::{
    CancellationToken,
    profile::backup::Rollback,
    settings::Store,
    updates::{self, Options, Package, Release},
};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::runtime::Handle;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[derive(Default)]
struct Hub {
    options: Store<Options>,
    unavailable: Option<String>,
    error: Option<String>,
    checked: bool,
    checking: bool,
    saving: bool,
    latest: Option<Release>,
    active: Option<(CancellationToken, u64)>,
    package: Option<Arc<Package>>,
    deferred: bool,
}
impl Global for Hub {}
impl Hub {
    fn busy(&self) -> bool {
        self.checking || self.saving || self.active.is_some()
    }
}

pub(in crate::workspace) struct Editor {
    directory: Entity<Field>,
    review: Option<Arc<Package>>,
}

fn save(options: Options, handle: &Handle, cx: &mut App) {
    let Some(dir) = Workspace::config_directory() else {
        return;
    };
    let state = cx.global_mut::<Hub>();
    if state.saving || state.unavailable.is_some() {
        return;
    }
    state.saving = true;
    state.error = None;
    let old = state.options.clone();
    let job = handle.spawn_blocking(move || old.save(&dir, options));
    cx.spawn(async move |cx| {
        let result = job
            .await
            .context(i18n::t("更新设置任务中断"))
            .and_then(|r| r);
        cx.update(|cx| {
            let state = cx.global_mut::<Hub>();
            state.saving = false;
            match result {
                Ok(store) => {
                    state.deferred = store.data.later > now();
                    state.options = store;
                }
                Err(e) => state.error = Some(e.to_string()),
            }
        });
    })
    .detach();
}
fn check(handle: &Handle, cx: &mut App) {
    let state = cx.global_mut::<Hub>();
    if state.busy() {
        return;
    }
    state.checking = true;
    state.error = None;
    state.deferred = false;
    let mut options = state.options.data.clone();
    if options.automatic {
        options.checked = now();
        options.later = 0;
        save(options, handle, cx);
    }
    let task = handle.spawn(updates::check());
    cx.spawn(async move |cx| {
        let result = task.await.context(i18n::t("更新检查中断")).and_then(|r| r);
        cx.update(|cx| {
            let state = cx.global_mut::<Hub>();
            state.checking = false;
            match result {
                Ok(latest) => {
                    if state.latest.as_ref().map(Release::sha256)
                        != latest.as_ref().map(Release::sha256)
                    {
                        state.package = None;
                    }
                    state.latest = latest;
                    state.checked = true;
                }
                Err(e) => {
                    state.latest = None;
                    state.package = None;
                    state.checked = false;
                    state.error = Some(e.to_string());
                }
            }
        });
    })
    .detach();
}

fn download(dir: PathBuf, handle: &Handle, cx: &mut App) {
    let state = cx.global_mut::<Hub>();
    if state.busy() {
        return;
    }
    let Some(release) = state.latest.clone().filter(|r| r.newer()) else {
        return;
    };
    let stop = CancellationToken::new();
    state.active = Some((stop.clone(), 0));
    state.error = None;
    state.package = None;
    let (tx, mut rx) = tokio::sync::watch::channel(0);
    let task = handle.spawn(async move { release.download(dir, tx, stop).await });
    cx.spawn(async move |cx| {
        while rx.changed().await.is_ok() {
            let bytes = *rx.borrow_and_update();
            cx.update(|cx| {
                if let Some((_, current)) = &mut cx.global_mut::<Hub>().active {
                    *current = bytes
                }
            });
        }
        let result = task
            .await
            .context(i18n::t("更新下载任务中断"))
            .and_then(|r| r);
        cx.update(|cx| {
            let state = cx.global_mut::<Hub>();
            state.active = None;
            match result {
                Ok(package) => state.package = Some(Arc::new(package)),
                Err(err) => state.error = Some(err.to_string()),
            }
        });
    })
    .detach();
}

impl Workspace {
    pub(in crate::workspace) fn init_updates(
        handle: &Handle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !cx.has_global::<Hub>() {
            let mut hub = Hub::default();
            if let Some(dir) = Self::config_directory() {
                match Store::<Options>::load(&dir) {
                    Ok(store) => hub.options = store,
                    Err(err) => hub.unavailable = Some(err.to_string()),
                }
            } else {
                hub.unavailable = Some(i18n::t("无法保存更新偏好").into());
            }
            let due = !crate::launch::safe_mode() && hub.options.data.due(now());
            cx.set_global(hub);
            if due {
                check(handle, cx)
            }
            App::on_app_quit(cx, |cx| {
                if let Some((stop, _)) = &cx.global::<Hub>().active {
                    stop.cancel()
                }
                async {}
            })
            .detach();
        }
        cx.observe_global_in::<Hub>(w, |_, _, cx| cx.notify())
            .detach();
    }
    pub(crate) fn has_update(&self, cx: &App) -> bool {
        let state = cx.global::<Hub>();
        !state.deferred && state.latest.as_ref().is_some_and(Release::newer)
    }
    pub(crate) fn open_updates(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let dir = directories::UserDirs::new()
            .map(|d| {
                d.download_dir()
                    .unwrap_or(d.home_dir())
                    .display()
                    .to_string()
            })
            .unwrap_or_default();
        let editor = Editor {
            directory: Field::new(cx, 1, "下载目录", &dir, false),
            review: None,
        };
        self.open_tool(Tool::Updates(Box::new(editor)), None, w, cx)
    }
    fn choose_directory(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Tool::Updates(e)) = &self.tool else {
            return;
        };
        let field = e.directory.clone();
        let select = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(i18n::t("选择下载目录").into()),
        });
        cx.spawn_in(w, async move |ui, cx| {
            let result = select
                .await
                .context(i18n::t("无法选择目录"))
                .and_then(|r| r);
            let _ = ui.update_in(cx, |d, _, cx| {
                if !matches!(&d.tool,Some(Tool::Updates(e)) if e.directory==field) {
                    return;
                }
                match result {
                    Ok(Some(mut paths)) => {
                        if let Some(path) = paths.pop().as_deref().and_then(|p| p.to_str()) {
                            field.update(cx, |f, cx| f.set(path, cx));
                        }
                    }
                    Err(err) => d.tool_error = Some(err.to_string()),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn can_install(&self, cx: &App) -> bool {
        !self.locked
            && self.tabs.is_empty()
            && !self.ops.busy()
            && !self.profiles.busy
            && !self.profiles.modified(cx)
            && self.profiles.editor.secret.read(cx).text().is_empty()
            && cx.windows().len() <= 1
            && !cx.global::<Hub>().busy()
    }
    fn installer(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy || !self.can_install(cx) {
            return;
        }
        let Some(Tool::Updates(e)) = &mut self.tool else {
            return;
        };
        let Some(package) = cx.global::<Hub>().package.clone() else {
            return;
        };
        if !e.review.as_ref().is_some_and(|p| Arc::ptr_eq(&package, p)) {
            e.review = Some(package);
            cx.notify();
            return;
        }
        let Some(dir) = self.directory.clone() else {
            return;
        };
        self.tool_busy = true;
        self.tool_error = None;
        let check = package.clone();
        let job = self.runtime.spawn_blocking(move || {
            check.recheck()?;
            Rollback::checkpoint(&dir)?;
            Ok::<_, anyhow::Error>(())
        });
        cx.spawn_in(w, async move |ui, cx| {
            let result = job.await.context(i18n::t("安装前检查中断")).and_then(|r| r);
            let _ = ui.update_in(cx, |d, _, cx| {
                d.tool_busy = false;
                let valid = d.can_install(cx)
                    && cx
                        .global::<Hub>()
                        .package
                        .as_ref()
                        .is_some_and(|p| Arc::ptr_eq(&package, p));
                if let Some(Tool::Updates(e)) = &mut d.tool {
                    e.review = None;
                    match result {
                        Ok(()) if valid => cx.open_with_system(package.path()),
                        Ok(()) => d.tool_error = Some(i18n::t("窗口状态已变化，请重新确认").into()),
                        Err(err) => {
                            d.tool_error = Some(err.to_string());
                            cx.global_mut::<Hub>().package = None;
                        }
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
}

#[cfg(feature = "ui-smoke")]
impl Workspace {
    pub(crate) fn update_info_for_test(&self, cx: &App) -> (bool, bool, bool, bool) {
        let h = cx.global::<Hub>();
        (
            h.options.data.automatic,
            h.checked,
            h.busy(),
            h.error.is_some() || h.unavailable.is_some(),
        )
    }
}
