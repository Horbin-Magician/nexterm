//! RFC 1928 CONNECT. This listener offers no password authentication and the
//! UI explicitly warns before expanding its bind address beyond loopback.
use super::Destination;
use anyhow::{Result, bail, ensure};
use std::net::{Ipv4Addr, Ipv6Addr};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

pub(super) async fn reply(stream: &mut TcpStream, status: u8) -> Result<()> {
    // The SSH peer does not report its ephemeral outbound source address.
    stream
        .write_all(&[5, status, 0, 1, 0, 0, 0, 0, 0, 0])
        .await?;
    Ok(())
}
pub(super) async fn request(s: &mut TcpStream) -> Result<Destination> {
    ensure!(s.read_u8().await? == 5, i18n::t("需要 SOCKS5 客户端"));
    let n = s.read_u8().await?;
    let mut methods = vec![0; n as usize];
    s.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        s.write_all(&[5, 255]).await?;
        bail!(i18n::t("未提供支持的 SOCKS5 认证方式"));
    }
    s.write_all(&[5, 0]).await?;
    let mut header = [0; 4];
    s.read_exact(&mut header).await?;
    let host = match header[3] {
        1 => Ipv4Addr::from(s.read_u32().await?).to_string(),
        4 => Ipv6Addr::from(s.read_u128().await?).to_string(),
        3 => {
            let n = s.read_u8().await?;
            let mut name = vec![0; n as usize];
            s.read_exact(&mut name).await?;
            String::from_utf8(name).unwrap_or_default()
        }
        _ => {
            reply(s, 8).await?;
            bail!(i18n::t("地址类型不受支持"));
        }
    };
    let port = s.read_u16().await?;
    // Consume a complete request before reporting an unsupported operation.
    // Closing with unread bytes can discard the reply with a TCP reset.
    if header[..3] != [5, 1, 0] {
        reply(s, 7).await?;
        bail!(i18n::t("只支持 SOCKS5 CONNECT"));
    }
    if crate::validate_target(&host, port, "request").is_err() {
        reply(s, 8).await?;
        bail!(i18n::t("无效的 SOCKS5 目标"));
    }
    Ok(Destination { host, port })
}
