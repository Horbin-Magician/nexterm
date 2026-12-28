//! Native test driver used only by tests/m1.py. Each stage runs in a new
//! process with its own GPUI window and the same disposable profile folder.
use anyhow::{Result, bail, ensure};
use gpui::*;
use nexterm_session::{
    Input,
    profile::{Method, ProfileId},
};
use std::{fs, path::Path};
use zeroize::Zeroizing;

use super::{
    Cx, Desk, Ui, active, capture, login_form, press, settle,
    targets::{Target, click},
    text, until, until_root,
};
use crate::{
    profiles::{Area, Manage, Navigation, Side, Slot},
    tab::{Page, Phase},
};

const RECONNECT: &str = if cfg!(target_os = "macos") {
    "cmd-shift-r"
} else {
    "ctrl-shift-r"
};
const FIND: &str = if cfg!(target_os = "macos") {
    "cmd-f"
} else {
    "ctrl-f"
};
const SAVE: &str = if cfg!(target_os = "macos") {
    "cmd-s"
} else {
    "ctrl-s"
};

async fn saved(ui: &Desk, cx: &mut Cx, count: usize) -> Result<()> {
    until_root(ui, cx, "save", |app| !app.profiles.busy).await?;
    ui.read_with(cx, |app, cx| {
        let p = &app.profiles;
        ensure!(
            p.error.is_none() && p.load_error.is_none(),
            "profile save failed"
        );
        ensure!(
            p.book.entries().len() == count,
            "unexpected profile count {} (expected {count})",
            p.book.entries().len()
        );
        ensure!(!p.modified(cx), "form still dirty after save");
        Ok::<_, anyhow::Error>(())
    })?
}

fn navigate(ui: &Desk, cx: &mut Cx, action: Navigation) -> Result<()> {
    ui.update_in(cx, |app, w, cx| app.navigate(action, w, cx))?;
    Ok(())
}

async fn identity_picker(ui: &Desk, cx: &mut Cx, root: &Path) -> Result<()> {
    let key = root.join("client_key");
    ui.update_in(cx, |d, w, cx| {
        d.profiles.controls.handle(Area::Identity).focus(w, cx);
        d.profiles
            .editor
            .secret
            .update(cx, |f, cx| f.set("disposable", cx));
    })?;
    settle(cx).await;
    for chosen in [None, None, Some(key.clone())] {
        let cancelled = chosen.is_none();
        let (send, recv) = tokio::sync::oneshot::channel();
        ui.update_in(cx, |d, _, _| d.profiles.test_identity = Some(recv))?;
        press(cx, "space").await?;
        ensure!(
            ui.update_in(cx, |d, w, cx| {
                // Simulate focus loss while a native panel owns keyboard input.
                w.blur(cx);
                d.profiles.choosing_identity && d.profiles.test_identity.is_none()
            })?,
            "Space did not reopen the identity picker"
        );
        ensure!(send.send(chosen).is_ok());
        until_root(ui, cx, "key picker", |d| !d.profiles.choosing_identity).await?;
        ensure!(
            ui.update_in(cx, |d, w, cx| {
                let p = &d.profiles;
                p.controls.handle(Area::Identity).is_focused(w)
                    && p.editor.identity.as_ref() == Some(&key)
                    && p.editor.secret.read(cx).text() == if cancelled { "disposable" } else { "" }
            })?,
            "key picker lost focus, changed the path or mishandled the passphrase"
        );
    }
    Ok(())
}

async fn setup(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path, demo: bool) -> Result<()> {
    let form = login_form(ui, cx, root).await?;
    ensure!(
        form.host == "127.0.0.1" && form.user == "demo",
        "form entry failed"
    );
    ui.update_in(cx, |app, _, cx| {
        let e = &mut app.profiles.editor;
        e.name.update(cx, |f, cx| {
            f.set(
                if demo {
                    "本机 SSH 演示"
                } else {
                    "开发机"
                },
                cx,
            )
        });
        e.group.update(cx, |f, cx| f.set("开发环境", cx));
        if demo {
            e.method = Method::Key;
            e.identity = Some(root.join("client_key"));
            e.clear_secret(None, cx);
        }
        cx.notify();
    })?;
    press(cx, SAVE).await?;
    saved(ui, cx, 1).await?;
    if demo {
        return Ok(());
    }
    ui.update_in(cx, |app, _, cx| {
        app.profiles
            .editor
            .name
            .update(cx, |f, cx| f.set("开发机 Web", cx));
    })?;
    click(cx, Target::Button("new-profile")).await?;
    ensure!(
        ui.read_with(cx, |app, _| app.profiles.pending == Some(Navigation::New))?,
        "unsaved changes not protected"
    );
    press(cx, "escape").await?;
    press(cx, SAVE).await?;
    saved(ui, cx, 1).await?;
    let secret = ui.read_with(cx, |d, _| d.profiles.editor.secret.clone())?;
    super::targets::click_field(cx, secret).await?;
    press(cx, "shift-tab").await?;
    press(cx, "left").await?;
    press(cx, "right").await?;
    ensure!(
        ui.read_with(cx, |app, cx| !app
            .profiles
            .editor
            .secret
            .read(cx)
            .text()
            .is_empty())?,
        "saving or moving the cursor consumed the credential"
    );
    text(cx, "x").await?;
    ensure!(
        ui.read_with(cx, |app, cx| app.profiles.editor.user.read(cx).text()
            == "demox"
            && app.profiles.editor.secret.read(cx).text().is_empty())?,
        "credential followed the edited account"
    );
    ensure!(ui.read_with(
        cx,
        |app, cx| app.profiles.editor.secret.read(cx).placeholder() == "连接目标已更改，凭据已清空"
    )?);
    capture(cx, out, "credential-cleared.png").await?;
    navigate(ui, cx, Navigation::Quit)?;
    ensure!(
        ui.read_with(cx, |app, _| app.profiles.pending == Some(Navigation::Quit))?,
        "closing did not protect the draft"
    );
    press(cx, "escape").await?;
    press(cx, "backspace").await?;
    press(cx, "tab").await?;
    keyboard_form(ui, cx, &form.port.to_string(), out).await?;
    text(cx, "test-only-credential").await?;
    ensure!(ui.read_with(cx, |app, cx| {
        app.profiles.editor.secret.read(cx).placeholder().is_empty()
    })?);
    saved(ui, cx, 1).await?;
    for (idx, (name, group, key)) in [
        ("构建节点", "开发环境", "client_key"),
        ("归档服务器", "运维", "protected_key"),
        ("待删除", "运维", "client_key"),
    ]
    .into_iter()
    .enumerate()
    {
        if idx == 0 {
            for area in [Area::Auth, Area::Actions, Area::Manage] {
                press(cx, "tab").await?;
                ensure!(
                    ui.update_in(cx, |d, w, _| d.profiles.controls.active(w))? == Some(area),
                    "failed to focus {area:?}"
                );
            }
            // A user can press the next key before the compositor delivers
            // focus callbacks. Exercise that path without a timer between keys.
            ensure!(
                ui.read_with(cx, |d, _| d.profiles.controls.manage == Manage::Duplicate)?,
                "manage should start on Duplicate immediately"
            );
            super::composition_key(cx, "left")?;
            ensure!(ui.read_with(cx, |d, _| d.profiles.controls.manage == Manage::Connection)?);
            settle(cx).await;
            ensure!(
                ui.read_with(cx, |d, _| d.profiles.controls.manage == Manage::Connection)?,
                "focus callback reset the selected action"
            );
            press(cx, "tab").await?;
            for expected in [
                Side::New,
                Side::Organize,
                Side::Palette,
                Side::Layout,
                Side::Settings,
                Side::Reload,
                Side::Local,
                Side::New,
            ] {
                ensure!(
                    ui.update_in(cx, |d, w, _| d.profiles.controls.active(w)
                        == Some(Area::Sidebar)
                        && d.profiles.controls.side == expected)?,
                    "missing sidebar focus {expected:?}"
                );
                press(cx, "right").await?;
            }
            press(cx, "shift-tab").await?;
            ensure!(
                ui.update_in(cx, |d, w, _| d.profiles.controls.active(w))? == Some(Area::Manage)
            );
            until_root(ui, cx, "manage focus", |d| {
                d.profiles.controls.manage == Manage::Duplicate
            })
            .await?;
            super::activate(cx).await?;
            ensure!(ui.read_with(cx, |d, cx| {
                d.profiles.editor.name.read(cx).text().ends_with("副本")
            })?);
        } else {
            click(cx, Target::Button("duplicate-profile")).await?;
        }
        ui.update_in(cx, |app, _, cx| {
            let e = &mut app.profiles.editor;
            ensure!(
                e.secret.read(cx).text().is_empty(),
                "duplicate kept old password"
            );
            e.name.update(cx, |f, cx| f.set(name, cx));
            e.group.update(cx, |f, cx| f.set(group, cx));
            e.method = Method::Key;
            e.identity = Some(root.join(key));
            if key == "protected_key" {
                let password = Zeroizing::new(fs::read_to_string(root.join("secret"))?);
                e.secret.update(cx, |f, cx| f.set(&password, cx));
            }
            cx.notify();
            Ok::<_, anyhow::Error>(())
        })??;
        press(cx, SAVE).await?;
        saved(ui, cx, idx + 2).await?;
    }
    click(cx, Target::Button("remove-profile")).await?;
    press(cx, "escape").await?;
    saved(ui, cx, 4).await?;
    click(cx, Target::Button("remove-profile")).await?;
    press(cx, "enter").await?;
    ensure!(
        ui.read_with(cx, |d, _| d.profiles.pending == Some(Navigation::Delete))?,
        "Enter approved deletion"
    );
    press(cx, "tab").await?;
    press(cx, "space").await?;
    press(cx, "shift-tab").await?;
    super::release(cx, "space")?;
    ensure!(
        ui.read_with(cx, |d, _| d.profiles.pending == Some(Navigation::Delete))?,
        "moving focus during Space approved deletion"
    );
    press(cx, "tab").await?;
    super::activate(cx).await?;
    saved(ui, cx, 3).await?;
    ensure!(
        root.join("client_key").exists(),
        "deleting metadata removed a key"
    );
    Ok(())
}

fn find_profile(ui: &Desk, cx: &mut Cx, name: &str) -> Result<ProfileId> {
    ui.read_with(cx, |app, _| {
        app.profiles
            .book
            .entries()
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.id)
    })?
    .ok_or_else(|| anyhow::anyhow!("missing saved profile {name}"))
}

async fn live(ui: &Ui, cx: &mut Cx) -> Result<()> {
    until(ui, cx, "fresh shell and SFTP", |app| {
        app.phase == Phase::Live
            && app.files.directory.is_some()
            && app
                .frame
                .as_ref()
                .is_some_and(|f| f.text().contains("你好 123"))
    })
    .await?;
    ensure!(
        ui.read_with(cx, |app, cx| app.retry_secret.read(cx).text().is_empty()
            && app.target.profile.user == "demo"
            && !app.frame.as_ref().unwrap().text().contains("m1-only-once"))?,
        "stale identity, secret or frame"
    );
    Ok(())
}

fn send(ui: &Ui, cx: &mut Cx, command: &str) -> Result<()> {
    ui.update_in(cx, |app, _, _| {
        app.send(Input::Text(format!("{command}\r")))
    })?;
    Ok(())
}

async fn closed(ui: &Ui, cx: &mut Cx) -> Result<()> {
    until(ui, cx, "closed", |app| {
        app.phase == Phase::Closed && app.session.is_none()
    })
    .await
}

async fn retry_prompt(ui: &Ui, cx: &mut Cx) -> Result<()> {
    press(cx, RECONNECT).await?;
    until(ui, cx, "reconnect prompt", |app| {
        app.page == Page::Reconnect
    })
    .await?;
    ensure!(
        ui.read_with(cx, |app, cx| app.retry_secret.read(cx).text().is_empty())?,
        "cached retry password"
    );
    Ok(())
}

async fn test_password(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    let secret = Zeroizing::new(fs::read_to_string(root.join("secret"))?);
    let expected = fs::read_to_string(root.join("fingerprint"))?;
    let selected = find_profile(ui, cx, "开发机 Web")?;
    press(cx, FIND).await?;
    text(cx, "开发").await?;
    press(cx, "shift-tab").await?;
    press(cx, "right").await?;
    ensure!(ui.read_with(cx, |d, _| d.profiles.controls.side == Side::Clear)?);
    super::activate(cx).await?;
    ensure!(ui.read_with(cx, |d, cx| d.profiles.search.read(cx).text().is_empty())?);
    press(cx, "shift-tab").await?;
    press(cx, "shift-tab").await?;
    press(cx, "right").await?;
    press(cx, "right").await?;
    super::activate(cx).await?;
    settle(cx).await;
    super::targets::center(cx, Target::Button("command-new"))?;
    press(cx, "escape").await?;
    press(cx, FIND).await?;
    press(cx, "shift-tab").await?;
    ensure!(ui.update_in(cx, |d, w, _| d.profiles.controls.active(w))? == Some(Area::Groups));
    press(cx, "left").await?;
    ensure!(ui.read_with(cx, |d, _| d.profiles.collapsed.contains("开发环境"))?);
    press(cx, FIND).await?;
    press(cx, "down").await?;
    let archive = find_profile(ui, cx, "归档服务器")?;
    ensure!(
        ui.read_with(cx, |app, _| app.profiles.highlighted == Some(archive))?,
        "keyboard selected a collapsed profile"
    );
    // Candidate navigation must not select a profile, clear the query,
    // change focus, or submit the form until the input method commits.
    let search = ui.read_with(cx, |app, _| app.profiles.search.clone())?;
    search.update_in(cx, |f, w, cx| {
        f.replace_and_mark_text_in_range(None, "demo", None, w, cx)
    })?;
    let before = ui.read_with(cx, |app, _| app.profiles.highlighted)?;
    for key in ["down", "tab", "enter", "escape"] {
        super::composition_key(cx, key)?;
        ensure!(ui.read_with(cx, |app, _| app.profiles.highlighted == before)?);
        ensure!(search.update_in(cx, |f, w, _| f.composing()
            && f.clone_focus().is_focused(w)
            && f.text() == "demo")?);
    }
    search.update_in(cx, |f, w, cx| f.replace_text_in_range(None, "demo", w, cx))?;
    press(cx, "down").await?;
    press(cx, "down").await?;
    let build = find_profile(ui, cx, "构建节点")?;
    ensure!(
        ui.read_with(cx, |app, _| app.profiles.highlighted == Some(build))?,
        "keyboard navigation did not follow the filtered list"
    );
    capture(cx, out, "search-candidate.png").await?;
    press(cx, "up").await?;
    ensure!(
        ui.read_with(cx, |app, _| app.profiles.highlighted == Some(selected))?,
        "up arrow selected the wrong profile"
    );
    press(cx, "escape").await?;
    ui.update_in(cx, |app, _, cx| {
        app.profiles.collapsed.clear();
        cx.notify();
    })?;
    text(cx, "no-matching-host").await?;
    press(cx, FIND).await?;
    text(cx, "web").await?;
    ensure!(
        ui.read_with(cx, |app, cx| {
            let p = &app.profiles;
            let search = p.search.read(cx).text();
            search == "web" && p.book.filtered(search).len() == 1
        })?,
        "search failed"
    );
    press(cx, "enter").await?;
    ui.update_in(cx, |app, _, cx| {
        ensure!(
            app.profiles.editor.id == selected
                && app.profiles.editor.secret.read(cx).text().is_empty(),
            "search selected wrong profile or restored credentials"
        );
        app.profiles.clear_search(cx);
        Ok::<_, anyhow::Error>(())
    })??;
    ensure!(
        ui.update_in(cx, |d, w, cx| d
            .profiles
            .editor
            .secret
            .read(cx)
            .clone_focus()
            .is_focused(w))?,
        "selected password profile lost credential focus"
    );
    capture(cx, out, "profiles.png").await?;
    cx.update(|window, _| window.resize(size(px(760.), px(550.))))?;
    capture(cx, out, "compact.png").await?;
    let key_id = find_profile(ui, cx, "构建节点")?;
    navigate(ui, cx, Navigation::Select(key_id))?;
    capture(cx, out, "compact-key.png").await?;
    identity_picker(ui, cx, root).await?;
    navigate(ui, cx, Navigation::Select(selected))?;
    cx.update(|window, _| window.resize(size(px(1120.), px(700.))))?;
    text(cx, &secret).await?;
    press(cx, "enter").await?;
    let desk = ui;
    ensure!(
        desk.read_with(cx, |app, cx| app
            .profiles
            .editor
            .secret
            .read(cx)
            .text()
            .is_empty())?,
        "login password retained"
    );
    let ui = &active(desk, cx)?;
    until(ui, cx, "first-use confirmation", |app| {
        app.pending_host.is_some()
    })
    .await?;
    ui.update_in(cx, |app, _, _| {
        ensure!(
            app.pending_host
                .as_ref()
                .is_some_and(|p| p.fingerprint == expected && p.host == "127.0.0.1"),
            "unexpected host fingerprint"
        );
        Ok::<_, anyhow::Error>(())
    })??;
    press(cx, "tab").await?;
    press(cx, "enter").await?;
    ensure!(
        ui.read_with(cx, |t, _| t.pending_host.is_some())?,
        "Enter approved the focused trust action"
    );
    capture(cx, out, "trust-focused.png").await?;
    super::activate(cx).await?;
    live(ui, cx).await?;
    send(ui, cx, "echo m1-only-once")?;
    until(ui, cx, "once-only echo", |app| {
        app.frame
            .as_ref()
            .is_some_and(|f| f.text().contains("reply=m1-only-once"))
    })
    .await?;
    retry_prompt(ui, cx).await?;
    press(cx, "escape").await?;
    ensure!(
        ui.read_with(cx, |app, _| app.phase == Phase::Live
            && app.page == Page::Terminal)?,
        "cancel broke live session"
    );
    desk.update_in(cx, |app, w, cx| {
        app.show_profiles(w, cx);
        app.profiles
            .editor
            .user
            .update(cx, |f, cx| f.set("edited-user", cx));
    })?;
    press(cx, SAVE).await?;
    saved(desk, cx, 3).await?;
    press(cx, "escape").await?;
    send(ui, cx, "exit")?;
    closed(ui, cx).await?;
    ensure!(
        ui.read_with(cx, |app, _| app
            .frame
            .as_ref()
            .is_some_and(|f| f.text().contains("reply=m1-only-once")))?,
        "lost the last screen"
    );
    capture(cx, out, "closed.png").await?;
    retry_prompt(ui, cx).await?;
    capture(cx, out, "reconnect.png").await?;
    for key in ["tab", "tab", "tab"] {
        press(cx, key).await?;
    }
    ensure!(ui.update_in(cx, |t, w, cx| {
        t.retry_secret.read(cx).clone_focus().is_focused(w)
    })?);
    press(cx, "enter").await?;
    ensure!(
        ui.read_with(cx, |app, _| app.retry_error.is_some()
            && app.session.is_none())?,
        "submitted empty retry password"
    );
    capture(cx, out, "retry-required.png").await?;
    text(cx, "not-the-test-secret").await?;
    press(cx, "enter").await?;
    until(ui, cx, "rejected login", |app| {
        app.retry_error
            .as_ref()
            .is_some_and(|e| e.contains("认证失败"))
    })
    .await?;
    ensure!(
        ui.read_with(cx, |app, cx| app.retry_secret.read(cx).text().is_empty()
            && app
                .frame
                .as_ref()
                .is_some_and(|f| f.text().contains("reply=m1-only-once")))?,
        "failed retry lost the last screen"
    );
    text(cx, &secret).await?;
    press(cx, "enter").await?;
    live(ui, cx).await?;
    let generation = ui.read_with(cx, |app, _| app.generation)?;
    fs::copy(root.join("sample.bin"), root.join("interrupted.bin"))?;
    ui.update_in(cx, |app, _, cx| {
        app.transfer(root.join("interrupted.bin"), None)?;
        cx.notify();
        Ok::<_, anyhow::Error>(())
    })??;
    until(ui, cx, "active upload", |app| {
        app.files.progress().is_some()
    })
    .await?;
    retry_prompt(ui, cx).await?;
    text(cx, &secret).await?;
    ensure!(
        ui.read_with(cx, |app, _| app.files.transferring())?,
        "upload ended before reconnect"
    );
    press(cx, "enter").await?;
    until(ui, cx, "live reconnect", |app| app.generation > generation).await?;
    live(ui, cx).await?;
    ensure!(
        ui.read_with(cx, |app, _| !app.files.transferring()
            && app.files.error.is_none())?,
        "previous transfer leaked"
    );
    ui.update_in(cx, |app, _, cx| {
        app.transfer(root.join("sample.bin"), None)?;
        cx.notify();
        Ok::<_, anyhow::Error>(())
    })??;
    until(ui, cx, "new SFTP upload", |app| {
        app.files.directory.as_ref().is_some_and(|dir| {
            dir.entries
                .iter()
                .any(|file| file.name == "sample.bin" && file.size == Some(2_097_152))
        })
    })
    .await?;
    ui.update_in(cx, |app, _, cx| {
        app.transfer(
            root.join("after-reconnect.bin"),
            Some("sample.bin".to_owned()),
        )?;
        cx.notify();
        Ok::<_, anyhow::Error>(())
    })??;
    until(ui, cx, "new SFTP download", |app| !app.files.transferring()).await?;
    send(ui, cx, "echo 重连成功")?;
    until(ui, cx, "echo after reconnect", |app| {
        app.frame
            .as_ref()
            .is_some_and(|f| f.text().contains("reply=重连成功"))
    })
    .await?;
    capture(cx, out, "connected.png").await?;
    ui.update_in(cx, |app, w, cx| app.disconnect(w, cx))?;
    closed(ui, cx).await?;
    Ok(())
}

async fn test_key(ui: &Desk, cx: &mut Cx, root: &Path, protected: bool) -> Result<()> {
    let name = if protected {
        "归档服务器"
    } else {
        "构建节点"
    };
    let id = find_profile(ui, cx, name)?;
    ui.update_in(cx, |app, w, cx| app.show_profiles(w, cx))?;
    navigate(ui, cx, Navigation::Select(id))?;
    let secret = Zeroizing::new(fs::read_to_string(root.join("secret"))?);
    if protected {
        press(cx, "enter").await?;
        until_root(ui, cx, "local passphrase prompt", |app| {
            app.in_profiles()
                && app
                    .profiles
                    .error
                    .as_ref()
                    .is_some_and(|e| e.message.contains("请输入私钥口令"))
        })
        .await?;
        text(cx, &secret).await?;
    }
    press(cx, "enter").await?;
    let ui = &active(ui, cx)?;
    live(ui, cx).await?;
    send(ui, cx, if protected { "exit" } else { "drop-connection" })?;
    closed(ui, cx).await?;
    if protected {
        retry_prompt(ui, cx).await?;
        text(cx, &secret).await?;
        press(cx, "enter").await?;
    } else {
        ensure!(
            ui.read_with(cx, |app, _| app.message.is_some())?,
            "lost connection was not reported"
        );
        press(cx, RECONNECT).await?;
    }
    live(ui, cx).await?;
    send(ui, cx, "exit")?;
    closed(ui, cx).await?;
    if !protected {
        // Only touch the fixture's freshly created database.
        let path = root.join("known_hosts");
        let original = fs::read_to_string(&path)?;
        let port = fs::read_to_string(root.join("port"))?;
        let public = fs::read_to_string(root.join("server_key.pub"))?;
        ensure!(
            original.trim() == format!("[127.0.0.1]:{port} {}", public.trim()),
            "unexpected known_hosts"
        );
        let other = fs::read_to_string(root.join("client_key.pub"))?;
        let wrong = format!("[127.0.0.1]:{port} {other}");
        fs::write(&path, &wrong)?;
        press(cx, RECONNECT).await?;
        until(ui, cx, "changed host key", |app| {
            app.retry_error
                .as_ref()
                .is_some_and(|e| e.contains("主机密钥已变更"))
        })
        .await?;
        ensure!(
            fs::read_to_string(&path)? == wrong,
            "changed host key replaced old record"
        );
        fs::write(&path, original)?;
        press(cx, "escape").await?;
    }
    Ok(())
}

pub(super) async fn run(mode: &str, ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    until_root(ui, cx, "read profile store", |app| !app.profiles.busy).await?;
    settle(cx).await;
    let step = mode.strip_prefix("--profile-").unwrap();
    // Only the read-only Q06 search fixture uses reserved documentation
    // addresses. All login scenarios must stay on this loopback server.
    let port: u16 = fs::read_to_string(root.join("port"))?.parse()?;
    ensure!(
        ui.read_with(cx, |app, _| app
            .profiles
            .book
            .entries()
            .iter()
            .enumerate()
            .all(|(i, p)| {
                let address = if step == "many" {
                    p.key_path.is_none()
                        && p.host
                            == if i % 2 == 0 {
                                format!("192.0.2.{}", i % 100 + 1)
                            } else {
                                format!("edge-{i:04}.test")
                            }
                } else {
                    p.host == "127.0.0.1"
                        && p.key_path
                            .as_ref()
                            .is_none_or(|path| path.parent() == Some(root))
                };
                address && p.port == port
            }))?,
        "not the expected test store"
    );
    match step {
        "save" | "demo" => setup(ui, cx, root, out, step == "demo").await?,
        "demo-check" => {
            setup(ui, cx, root, out, true).await?;
            press(cx, "enter").await?;
            let ui = &active(ui, cx)?;
            live(ui, cx).await?;
            send(ui, cx, "exit")?;
            closed(ui, cx).await?;
            press(cx, RECONNECT).await?;
            live(ui, cx).await?;
            send(ui, cx, "exit")?;
            closed(ui, cx).await?;
        }
        "run" => {
            test_password(ui, cx, root, out).await?;
            test_key(ui, cx, root, false).await?;
        }
        "check" => test_key(ui, cx, root, true).await?,
        "many" => many(ui, cx, out).await?,
        "invalid" => {
            ensure!(
                ui.read_with(cx, |app, _| app
                    .profiles
                    .load_error
                    .as_ref()
                    .is_some_and(|e| e.contains("777")))?,
                "unsupported version accepted"
            );
            capture(cx, out, "invalid-store.png").await?;
            click(cx, Target::Button("save-profile")).await?;
            ensure!(
                ui.read_with(cx, |d, _| d.profiles.error.is_none() && !d.profiles.busy)?,
                "disabled Save fired"
            );
            let host = ui.read_with(cx, |d, _| d.profiles.editor.host.clone())?;
            super::targets::click_field(cx, host).await?;
            login_form(ui, cx, root).await?;
            press(cx, SAVE).await?;
            ensure!(
                ui.read_with(cx, |app, _| app.profiles.book.entries().is_empty()
                    && !app.profiles.busy)?,
                "overwrote unsupported profile data"
            );
        }
        _ => bail!("unknown profile smoke step"),
    }
    fs::write(root.join(format!("{step}.passed")), "ok")?;
    Ok(())
}

/// Time real edits through paint of the search results. The fixture alternates
/// broad matches with exact, multi-word, grouped and empty results.
async fn many(ui: &Desk, cx: &mut Cx, out: &Path) -> Result<()> {
    use super::targets::Frame;
    use std::{
        fmt::Write,
        time::{Duration, Instant},
    };
    ensure!(ui.read_with(cx, |d, _| d.profiles.book.entries().len() == 1000)?);
    let mut timings = String::from("round\tcase\tmatches\tms\n");
    let queries = [
        ("node", 1000),
        ("node-0971", 1),
        ("node op2", 100),
        ("group-18", 25),
        ("nothing", 0),
        ("192.0.2.99", 10),
        ("edge-0121.test", 1),
        ("fleet-7", 125),
        ("值班区 zone-0", 250),
        ("op2 fleet-2", 25),
    ];
    press(cx, FIND).await?;
    for round in 0..10 {
        for (case, (query, expected)) in queries.iter().enumerate() {
            cx.update(|w, cx| {
                ensure!(w.dispatch_keystroke(Keystroke::parse(FIND)?, cx));
                Frame::current(w, cx).expected_query.set(Some(query));
                Frame::current(w, cx).results.set(None);
                Ok::<_, anyhow::Error>(())
            })??;
            let start = Instant::now();
            super::type_now(cx, query)?;
            let (count, painted) = loop {
                if let Some(sample) = cx.update(|w, cx| Frame::current(w, cx).results.get())? {
                    break sample;
                }
                ensure!(start.elapsed() < Duration::from_secs(3), "no results frame");
                cx.background_executor()
                    .timer(Duration::from_millis(2))
                    .await;
            };
            ensure!(
                count == *expected
                    && ui.read_with(cx, |d, cx| d.profiles.search.read(cx).text() == *query)?,
                "case {case}: painted {count}, expected {expected}"
            );
            // Compare exact visible identities and their order independently
            // of the timed paint callback. A matching count is insufficient.
            let ids = ui.read_with(cx, |d, cx| {
                d.profiles
                    .rows(cx)
                    .1
                    .into_iter()
                    .filter_map(|row| {
                        if let crate::profiles::ProfileRow::Entry(id) = row {
                            Some(id.as_u128() - 1)
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>()
            })?;
            let reference = (0u128..1000).filter(|&i| match case {
                0 => true,
                1 => i == 971,
                2 => i % 10 == 2,
                3 => i / 25 == 18,
                4 => false,
                5 => i % 100 == 98,
                6 => i == 121,
                7 => i % 8 == 7,
                8 => i % 4 == 0,
                9 => i % 10 == 2 && i % 8 == 2,
                _ => unreachable!(),
            });
            ensure!(
                ids.into_iter().eq(reference),
                "wrong result order or identity at case {case}"
            );
            writeln!(
                timings,
                "{round}\t{case}\t{count}\t{:.3}",
                painted.duration_since(start).as_secs_f64() * 1000.
            )?;
        }
    }
    fs::write(out.join("profile-search.tsv"), timings)?;
    press(cx, FIND).await?;
    text(cx, "node").await?;
    press(cx, "up").await?;
    capture(cx, out, "many-last.png").await?;
    super::targets::check_candidate(cx)?;
    press(cx, "down").await?;
    settle(cx).await;
    super::targets::check_candidate(cx)?;
    press(cx, "up").await?;
    press(cx, "enter").await?;
    ensure!(
        ui.read_with(cx, |d, cx| d
            .profiles
            .editor
            .name
            .read(cx)
            .text()
            .contains("node-0999"))?,
        "last result mismatch"
    );
    Ok(())
}

async fn keyboard_form(ui: &Desk, cx: &mut Cx, port: &str, out: &Path) -> Result<()> {
    let all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    cx.update(|w, _| w.resize(size(px(760.), px(550.))))?;
    press(cx, "shift-tab").await?;
    press(cx, "shift-tab").await?;
    press(cx, all).await?;
    text(cx, "65536").await?;
    press(cx, SAVE).await?;
    ensure!(
        ui.update_in(cx, |d, w, cx| {
            let p = &d.profiles;
            p.error.as_ref().and_then(|e| e.field) == Some(Slot::Port)
                && p.editor.port.read(cx).clone_focus().is_focused(w)
                && !p.busy
        })?,
        "invalid port did not focus the port field"
    );
    capture(cx, out, "port-error.png").await?;
    super::targets::center(cx, Target::Error("profile"))?;
    press(cx, all).await?;
    text(cx, port).await?;
    press(cx, "tab").await?;
    press(cx, "tab").await?;
    text(cx, "test-only-credential").await?;
    press(cx, "tab").await?;
    press(cx, "right").await?;
    press(cx, "tab").await?;
    ensure!(
        ui.update_in(cx, |d, w, cx| {
            let p = &d.profiles;
            p.editor.method == Method::Key
                && p.editor.secret.read(cx).text().is_empty()
                && p.editor.secret.read(cx).placeholder() == "认证方式已切换，凭据已清空"
                && p.controls.active(w) == Some(Area::Identity)
        })?,
        "keyboard auth change missed the picker or retained a secret"
    );
    press(cx, SAVE).await?;
    ensure!(ui.update_in(cx, |d, w, _| {
        let p = &d.profiles;
        p.error.as_ref().and_then(|e| e.field) == Some(Slot::Identity)
            && p.controls.active(w) == Some(Area::Identity)
    })?);
    capture(cx, out, "missing-key.png").await?;
    super::targets::center(cx, Target::Error("profile"))?;
    super::targets::check_profile(cx, false)?;
    // The path is synthetic and is never opened, saved or sent to SSH.
    let fake = format!("{}id_ed25519", "本机构建/项目 资料/".repeat(9));
    ui.update_in(cx, |d, _, cx| {
        d.profiles.editor.identity = Some(fake.clone().into());
        d.profiles.error = None;
        cx.notify();
    })?;
    for (width, height) in [
        (959., 623.),
        (960., 624.),
        (1120., 700.),
        (1920., 1080.),
        (760., 550.),
    ] {
        cx.update(|w, _| w.resize(size(px(width), px(height))))?;
        capture(cx, out, &format!("form-{width}.png")).await?;
        super::targets::check_profile(cx, true)?;
        ensure!(ui.update_in(cx, |d, w, _| d.profiles.controls.active(w)
            == Some(Area::Identity)
            && d.profiles.editor.identity.as_deref() == Some(Path::new(&fake)))?);
    }
    // At minimum height a long identity pushes the passphrase below
    // the scroll viewport. Keyboard focus must reveal the whole input.
    press(cx, "shift-tab").await?;
    press(cx, "shift-tab").await?;
    settle(cx).await;
    super::targets::check_passphrase(cx)?;
    press(cx, "tab").await?;
    press(cx, "tab").await?;
    settle(cx).await;
    super::targets::check_profile(cx, true)?;
    ui.update_in(cx, |d, _, cx| {
        d.profiles.editor.identity = None;
        cx.notify();
    })?;
    press(cx, "shift-tab").await?;
    press(cx, "left").await?;
    press(cx, "shift-tab").await?;
    ensure!(ui.update_in(cx, |d, w, cx| {
        d.profiles.editor.method == Method::Password
            && d.profiles
                .editor
                .secret
                .read(cx)
                .clone_focus()
                .is_focused(w)
    })?);
    Ok(())
}
