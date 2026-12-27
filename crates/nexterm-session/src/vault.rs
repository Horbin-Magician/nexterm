//! Native credential storage. The record name contains a random identifier,
//! never the endpoint, the user name or the display label. No file fallback.
use crate::profile::ProfileId;
use anyhow::{Result, bail, ensure};
use zeroize::Zeroizing;

#[cfg(any(windows, target_os = "macos"))]
fn entry(id: ProfileId) -> Result<keyring::Entry> {
    ensure!(!id.is_nil(), i18n::t("无效的系统凭据标识"));
    keyring::Entry::new("com.nexterm.ssh", &id.to_string())
        .map_err(|_| anyhow::anyhow!(i18n::t("无法访问系统凭据库")))
}
pub fn save(id: ProfileId, value: Zeroizing<String>) -> Result<()> {
    ensure!(
        !value.is_empty() && !value.contains('\0'),
        i18n::t("请填写有效的密码或口令")
    );
    #[cfg(any(windows, target_os = "macos"))]
    return entry(id)?
        .set_password(&value)
        .map_err(|_| anyhow::anyhow!(i18n::t("系统未授权或无法保存凭据")));
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = id;
        bail!(i18n::t("此平台尚不支持系统凭据库"))
    }
}
pub(crate) fn read(id: ProfileId) -> Result<Zeroizing<String>> {
    #[cfg(any(windows, target_os = "macos"))]
    return entry(id)?
        .get_password()
        .map(Zeroizing::new)
        .map_err(|_| anyhow::anyhow!(i18n::t("凭据不存在或系统拒绝读取，请当次输入")));
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = id;
        bail!(i18n::t("此平台尚不支持系统凭据库"))
    }
}
pub fn delete(id: ProfileId) -> Result<()> {
    #[cfg(any(windows, target_os = "macos"))]
    match entry(id)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        _ => bail!(i18n::t("系统未授权或无法删除凭据")),
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = id;
        bail!(i18n::t("此平台尚不支持系统凭据库"))
    }
}

pub enum Update {
    Create {
        label: String,
        profile: ProfileId,
        value: Zeroizing<String>,
    },
    Replace {
        id: ProfileId,
        value: Zeroizing<String>,
    },
    Remove(ProfileId),
}
/// Check that the book still matches the reference list the user reviewed
/// before changing the corresponding OS record under the same writer lock.
pub fn commit(
    book: &crate::profile::ProfileBook,
    directory: &std::path::Path,
    op: Update,
) -> Result<crate::profile::ProfileBook> {
    use crate::{network::VaultItem, profile::Change};
    use anyhow::Context;
    let mut network = book.network.clone();
    match op {
        Update::Create {
            label,
            profile,
            value,
        } => {
            let p = book.get(profile).context(i18n::t("会话已删除"))?;
            let id = ProfileId::new_v4();
            network.vault.insert(
                id,
                VaultItem {
                    label,
                    method: p.auth,
                },
            );
            network.bind(p, Some(id))?;
            let mut created = false;
            let result = book.guarded_commit(directory, Change::Network(Box::new(network)), || {
                save(id, value)?;
                created = true;
                Ok(())
            });
            if created && result.is_err() {
                delete(id).context(i18n::t("清除未关联凭据失败，请检查系统凭据库"))?;
            }
            result
        }
        Update::Replace { id, value } => {
            ensure!(network.vault.contains_key(&id), i18n::t("凭据引用已移除"));
            book.guarded_commit(directory, Change::Network(Box::new(network)), || {
                save(id, value)
            })
        }
        Update::Remove(id) => {
            ensure!(network.vault.contains_key(&id), i18n::t("凭据引用已移除"));
            network.forget(id);
            book.guarded_commit(directory, Change::Network(Box::new(network)), || delete(id))
        }
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Uses and removes a disposable record in the OS credential store"]
    fn disposable_native_credential_lifecycle() {
        let id = ProfileId::new_v4();
        assert!(read(id).is_err());
        let first = ProfileId::new_v4().to_string();
        let second = ProfileId::new_v4().to_string();
        save(id, first.clone().into()).unwrap();
        let found = read(id).is_ok_and(|v| v.as_str() == first);
        let changed =
            save(id, second.clone().into()).is_ok() && read(id).is_ok_and(|v| v.as_str() == second);
        delete(id).unwrap();
        assert!(found && changed && read(id).is_err());
    }
}
