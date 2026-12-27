//! The first TCP leg is either direct or an explicitly selected proxy.
//! Send only the intended host and port, with no URI credentials or headers
//! copied from user input. Never redial directly after a negotiation error.
use crate::network::{Proxy, ProxyKind};
use anyhow::{Context, Result, bail, ensure};
use std::net::IpAddr;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
};

pub(crate) fn address(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

pub(super) async fn connect(host: &str, port: u16, via: Option<&Proxy>) -> Result<TcpStream> {
    let Some(proxy) = via else {
        let socket = TcpStream::connect((host, port))
            .await
            .context(i18n::t("无法连接到主机"))?;
        socket.set_nodelay(true)?;
        return Ok(socket);
    };
    let mut socket = TcpStream::connect((proxy.host.as_str(), proxy.port))
        .await
        .with_context(|| {
            i18n::fmt!(
                "无法连接代理 {}",
                "Cannot connect to proxy {}",
                proxy.address()
            )
        })?;
    socket.set_nodelay(true)?;
    match proxy.kind {
        ProxyKind::Http => http(&mut socket, host, port).await,
        ProxyKind::Socks5 => socks(&mut socket, host, port).await,
    }
    .with_context(|| {
        i18n::fmt!(
            "{} 协商失败，未尝试直连",
            "{} negotiation failed. No direct connection attempted.",
            proxy.address()
        )
    })?;
    Ok(socket)
}
async fn http<S: AsyncRead + AsyncWrite + Unpin>(s: &mut S, host: &str, port: u16) -> Result<()> {
    let endpoint = address(host, port);
    ensure!(endpoint.is_ascii(), i18n::t("HTTP 代理需要 ASCII 主机名"));
    s.write_all(format!("CONNECT {endpoint} HTTP/1.1\r\nHost: {endpoint}\r\n\r\n").as_bytes())
        .await?;
    let mut headers = Vec::new();
    while !headers.ends_with(b"\r\n\r\n") {
        ensure!(headers.len() < 16384, i18n::t("HTTP 代理响应过大"));
        headers.push(s.read_u8().await?);
    }
    let status = std::str::from_utf8(headers.split(|c| *c == b'\r').next().unwrap_or_default())?;
    let mut parts = status.split_ascii_whitespace();
    ensure!(
        matches!(parts.next(), Some("HTTP/1.0" | "HTTP/1.1")),
        i18n::t("HTTP 响应版本无效")
    );
    let code = parts
        .next()
        .and_then(|v| v.parse::<u16>().ok())
        .context(i18n::t("HTTP 响应无效"))?;
    ensure!(
        (200..300).contains(&code),
        i18n::fmt!(
            "HTTP CONNECT 被拒绝（{code}）",
            "HTTP CONNECT rejected ({code})"
        )
    );
    Ok(())
}
async fn socks<S: AsyncRead + AsyncWrite + Unpin>(s: &mut S, host: &str, port: u16) -> Result<()> {
    s.write_all(&[5, 1, 0]).await?;
    ensure!(
        s.read_u16().await? == 0x0500,
        i18n::t("代理不支持免认证 SOCKS5")
    );
    let mut request = vec![5, 1, 0];
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            request.push(1);
            request.extend(ip.octets());
        }
        Ok(IpAddr::V6(ip)) => {
            request.push(4);
            request.extend(ip.octets());
        }
        Err(_) => {
            ensure!(
                host.is_ascii() && host.len() <= 255,
                i18n::t("SOCKS5 需要 ASCII 主机名")
            );
            request.extend([3, host.len() as u8]);
            request.extend(host.as_bytes());
        }
    }
    request.extend(port.to_be_bytes());
    s.write_all(&request).await?;
    ensure!(s.read_u8().await? == 5, i18n::t("无效的 SOCKS5 响应版本"));
    let result = s.read_u8().await?;
    ensure!(
        result == 0,
        i18n::fmt!(
            "SOCKS5 连接被拒绝（{result}）",
            "SOCKS5 connection rejected ({result})"
        )
    );
    ensure!(s.read_u8().await? == 0, i18n::t("无效的 SOCKS5 响应"));
    let len = match s.read_u8().await? {
        1 => 4,
        4 => 16,
        3 => s.read_u8().await? as usize,
        _ => bail!(i18n::t("SOCKS5 地址类型无效")),
    };
    let mut skip = [0u8; 257];
    s.read_exact(&mut skip[..len + 2]).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;
    #[tokio::test]
    async fn proxy_handshakes_do_not_consume_the_ssh_banner() {
        let (mut a, mut b) = duplex(512);
        b.write_all(b"HTTP/1.1 200 OK\r\nX-test: yes\r\n\r\nSSH")
            .await
            .unwrap();
        http(&mut a, "::1", 2222).await.unwrap();
        let mut head = [0; 3];
        a.read_exact(&mut head).await.unwrap();
        assert_eq!(&head, b"SSH");
        let mut req = [0; 256];
        let n = b.read(&mut req).await.unwrap();
        assert_eq!(
            &req[..n],
            b"CONNECT [::1]:2222 HTTP/1.1\r\nHost: [::1]:2222\r\n\r\n"
        );
        b.write_all(&[5, 0, 5, 0, 0, 3, 1, b'x', 0, 1, b'S'])
            .await
            .unwrap();
        socks(&mut a, "host", 2222).await.unwrap();
        assert_eq!(a.read_u8().await.unwrap(), b'S');
        let n = b.read(&mut req).await.unwrap();
        assert_eq!(&req[..n], b"\x05\x01\x00\x05\x01\x00\x03\x04host\x08\xae");
    }
    #[tokio::test]
    async fn refusals_are_not_tunnels() {
        let (mut a, mut b) = duplex(512);
        b.write_all(b"HTTP/1.1 407 auth\r\n\r\n").await.unwrap();
        assert!(http(&mut a, "test", 22).await.is_err());
        b.write_all(&[5, 2]).await.unwrap();
        assert!(socks(&mut a, "test", 22).await.is_err());
    }
}
