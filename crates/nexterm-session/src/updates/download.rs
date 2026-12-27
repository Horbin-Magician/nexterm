use super::*;
use crate::CancellationToken;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use tokio::{io::AsyncWriteExt, sync::watch};

#[derive(Clone)]
pub struct Package {
    path: PathBuf,
    release: Release,
}
impl Package {
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// Recheck the actual disk image immediately before the user opens it.
    pub fn recheck(&self) -> Result<()> {
        verify_file(&self.path, &self.release, &CancellationToken::new())
    }

    /// Never ask the OS to launch a package without keeping a local
    /// checkpoint. A blocked or unwritable profile file stops the handoff.
    pub fn prepare_to_open(&self, config: &Path) -> Result<()> {
        self.recheck()?;
        crate::profile::backup::Rollback::checkpoint(config)?;
        Ok(())
    }
}

fn verify_file(path: &Path, release: &Release, stop: &CancellationToken) -> Result<()> {
    let meta = fs::symlink_metadata(path).context(i18n::t("未找到下载的安装包"))?;
    ensure!(
        meta.is_file() && meta.len() == release.size(),
        i18n::t("下载未完成或文件大小已变化")
    );
    let mut file = File::open(path)?.take(release.size() + 1);
    let mut buf = vec![0; 128 * 1024];
    let mut h = Sha256::new();
    loop {
        ensure!(!stop.is_cancelled(), i18n::t("已取消更新下载"));
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    ensure!(
        hex(&h.finalize()) == release.sha256(),
        i18n::t("本地文件 SHA-256 校验失败，禁止安装")
    );
    Ok(())
}

pub(super) fn finish(
    file: NamedTempFile,
    release: Release,
    stop: CancellationToken,
) -> Result<Package> {
    verify_file(file.path(), &release, &stop)?;
    let path = file.path().with_file_name(release.filename());
    ensure!(!stop.is_cancelled(), i18n::t("已取消更新下载"));
    ensure!(
        same_file::Handle::from_file(file.as_file().try_clone()?)?
            == same_file::Handle::from_path(file.path())?,
        i18n::t("下载的临时文件已被替换")
    );
    file.persist_noclobber(&path).context(i18n::t(
        "无法保留安装包，请检查目录权限或选择没有同名文件的目录",
    ))?;
    crate::recovery::record(crate::recovery::Code::PackageVerified);
    Ok(Package { path, release })
}

impl Release {
    pub(super) async fn verified_response(&self) -> Result<Response> {
        let client = client()?;
        let sums = bounded(asset_response(&client, &self.sums).await?, 65536).await?;
        let manifest = bounded(asset_response(&client, &self.manifest).await?, 65536).await?;
        self.validate(&sums, &manifest)?;
        asset_response(&client, &self.installer).await
    }

    async fn receive(
        &self,
        dir: &Path,
        progress: watch::Sender<u64>,
        stop: &CancellationToken,
        mut response: Response,
    ) -> Result<NamedTempFile> {
        let file = NamedTempFile::new_in(dir).context(i18n::t("无法创建更新临时文件"))?;
        let mut writer = tokio::io::BufWriter::with_capacity(
            128 * 1024,
            tokio::fs::File::from_std(file.reopen()?),
        );
        let mut bytes = 0;
        let mut reported = 0;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| anyhow::anyhow!(i18n::t("更新下载中断")))?
        {
            ensure!(!stop.is_cancelled(), i18n::t("已取消更新下载"));
            bytes += chunk.len() as u64;
            ensure!(bytes <= self.size(), i18n::t("下载内容超过预期大小"));
            writer
                .write_all(&chunk)
                .await
                .context(i18n::t("更新写入失败"))?;
            if bytes - reported >= 512 * 1024 || bytes == self.size() {
                progress.send_replace(bytes);
                reported = bytes;
            }
        }
        ensure!(bytes == self.size(), i18n::t("下载不完整，已取消本次安装"));
        writer.flush().await?;
        writer.get_ref().sync_all().await?;
        Ok(file)
    }
    /// Closing the panel keeps downloading. Explicit cancellation drops
    /// the staged bytes and never affects the currently running binary.
    pub async fn download(
        &self,
        dir: PathBuf,
        progress: watch::Sender<u64>,
        stop: CancellationToken,
    ) -> Result<Package> {
        ensure!(self.newer(), i18n::t("当前版本无需更新"));
        self.stage(&dir, progress, stop, self.verified_response())
            .await
    }

    pub(super) async fn stage(
        &self,
        dir: &Path,
        progress: watch::Sender<u64>,
        stop: CancellationToken,
        response: impl Future<Output = Result<Response>>,
    ) -> Result<Package> {
        ensure!(
            dir.is_absolute() && dir.is_dir(),
            i18n::t("请选择可写的下载目录")
        );
        ensure!(
            !dir.join(self.filename()).try_exists()?,
            i18n::t("已有同名文件，请选择其他目录")
        );
        let receive = async { self.receive(dir, progress, &stop, response.await?).await };
        let file = tokio::select! {
            biased;
            _=stop.cancelled()=>bail!(i18n::t("已取消更新下载")),
            result=tokio::time::timeout(Duration::from_secs(360),receive)=>{
                result.context(i18n::t("更新下载超时"))??
            }
        };
        let release = self.clone();
        tokio::task::spawn_blocking(move || finish(file, release, stop))
            .await
            .context(i18n::t("安装包校验任务中断"))?
    }
}
