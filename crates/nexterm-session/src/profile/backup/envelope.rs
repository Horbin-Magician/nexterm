//! One non-negotiable suite per file version. Header fields are authenticated.
//! The file cannot supply KDF parameters or an unbounded allocation size.
use super::*;
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use argon2::{Algorithm, Argon2, Params, Version};

const MAGIC: &[u8; 8] = b"NEXTERM\0";
const VERSION: u16 = 1;
const HEADER: usize = 8 + 2 + 16 + 12;
const TAG: usize = 16;
const MAX: u64 = 8 * 1024 * 1024;

pub(super) fn validate_passphrase(s: &str) -> Result<()> {
    ensure!(
        s.chars().count() >= 8 && !s.trim().is_empty() && s.len() <= 4096,
        i18n::t("独立备份口令需至少 8 个字符，最长 4096 字节")
    );
    Ok(())
}
fn cipher(pass: &str, salt: &[u8]) -> Result<Aes256Gcm> {
    validate_passphrase(pass)?;
    let params = Params::new(65536, 3, 4, Some(32))
        .map_err(|_| anyhow::anyhow!(i18n::t("无法初始化口令参数")))?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(pass.as_bytes(), salt, key.as_mut())
        .map_err(|_| anyhow::anyhow!(i18n::t("备份口令处理失败")))?;
    Aes256Gcm::new_from_slice(key.as_ref())
        .map_err(|_| anyhow::anyhow!(i18n::t("无法初始化备份加密")))
}
fn nonce(header: &[u8]) -> Nonce<aes_gcm::aead::consts::U12> {
    let mut bytes = [0; 12];
    bytes.copy_from_slice(&header[26..HEADER]);
    bytes.into()
}

pub(super) fn write(path: &Path, pass: &str, body: &[u8]) -> Result<()> {
    ensure!(
        body.len() as u64 <= MAX - (HEADER + TAG) as u64,
        i18n::t("备份数据超过 8 MiB")
    );
    let parent = path
        .parent()
        .filter(|dir| dir.is_dir())
        .context(i18n::t("请选择可用的备份目录"))?;
    ensure!(!path.try_exists()?, i18n::t("目标已存在，请另选文件名"));
    let mut header = [0u8; HEADER];
    header[..8].copy_from_slice(MAGIC);
    header[8..10].copy_from_slice(&VERSION.to_be_bytes());
    getrandom::fill(&mut header[10..]).map_err(|_| anyhow::anyhow!(i18n::t("系统随机源不可用")))?;
    let sealed = cipher(pass, &header[10..26])?
        .encrypt(
            &nonce(&header),
            Payload {
                msg: body,
                aad: &header,
            },
        )
        .map_err(|_| anyhow::anyhow!(i18n::t("加密备份失败")))?;
    // Neither the destination nor its temporary sibling ever sees plaintext.
    let mut tmp = NamedTempFile::new_in(parent)?;
    tmp.write_all(&header)?;
    tmp.write_all(&sealed)?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(path)
        .context(i18n::t("写入备份失败，未覆盖已有文件"))?;
    Ok(())
}

pub(super) fn read(path: &Path, pass: &str) -> Result<Zeroizing<Vec<u8>>> {
    let meta = path.symlink_metadata().context(i18n::t("找不到备份文件"))?;
    ensure!(
        meta.is_file() && meta.len() <= MAX,
        i18n::t("请选择不超过 8 MiB 的普通备份文件")
    );
    let mut bytes = Vec::new();
    File::open(path)?.take(MAX + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() >= HEADER + TAG && bytes.len() as u64 <= MAX && bytes.starts_with(MAGIC),
        i18n::t("不是有效的 Nexterm 备份")
    );
    ensure!(
        bytes[8..10] == VERSION.to_be_bytes(),
        i18n::t("此备份格式需要匹配的 Nexterm 版本")
    );
    let (header, body) = bytes.split_at(HEADER);
    cipher(pass, &header[10..26])?
        .decrypt(
            &nonce(header),
            Payload {
                msg: body,
                aad: header,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| anyhow::anyhow!(i18n::t("备份口令错误或文件已损坏，未修改本机配置")))
}
