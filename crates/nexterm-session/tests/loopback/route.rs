//! End-to-end SSH with a fixed, loopback-only first hop. A test proxy
//! accepts exactly one connection to the specified disposable peer.
use super::*;
use nexterm_session::network::{Proxy, ProxyKind, Route};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream},
};

async fn fixture_entrance(peer: &Peer, kind: ProxyKind) -> (Proxy, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let proxy = Proxy {
        kind,
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
    };
    let port = peer.config().port;
    let server = tokio::spawn(async move {
        let (mut stream, addr) = listener.accept().await.unwrap();
        assert!(addr.ip().is_loopback());
        drop(listener);
        let mut origin = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        match kind {
            ProxyKind::Http => {
                let request =
                    format!("CONNECT 127.0.0.1:{port} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
                let mut bytes = vec![0; request.len()];
                stream.read_exact(&mut bytes).await.unwrap();
                assert_eq!(bytes, request.as_bytes());
                stream.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
            }
            ProxyKind::Socks5 => {
                let mut bytes = [0; 3];
                stream.read_exact(&mut bytes).await.unwrap();
                assert_eq!(bytes, [5, 1, 0]);
                stream.write_all(&[5, 0]).await.unwrap();
                let mut dest = [0; 8];
                stream.read_exact(&mut dest).await.unwrap();
                assert_eq!(dest, [5, 1, 0, 1, 127, 0, 0, 1]);
                assert_eq!(stream.read_u16().await.unwrap(), port);
                stream
                    .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
                    .await
                    .unwrap();
            }
        }
        // On Windows the last FIN can be accompanied by a connection reset.
        let _ = copy_bidirectional(&mut stream, &mut origin).await;
    });
    (proxy, server)
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn two_gateways_behind_each_proxy_isolate_pty_files_and_middle_hop_trust() {
    let first = Peer::start(true);
    let second = Peer::start(true);
    let target = Peer::start(false);
    for (a, b) in [(&first, &second), (&second, &target)] {
        fs::write(
            a.path("allow-jump"),
            format!("127.0.0.1 {}", b.read("port")),
        )
        .unwrap();
    }
    let route = |proxy, mismatch| {
        let mut middle = second.config();
        if mismatch {
            middle.trust = Trust::Pinned(first.read("fingerprint"));
        }
        Session::start_route(
            &Handle::current(),
            Route {
                hops: vec![first.config().into(), middle.into(), target.config().into()],
                proxy: Some(proxy),
            },
            Size::new(96, 25),
            Default::default(),
        )
        .unwrap()
    };
    for (i, kind) in [ProxyKind::Http, ProxyKind::Socks5].into_iter().enumerate() {
        let (proxy, server) = fixture_entrance(&first, kind).await;
        let (session, mut events) = route(proxy, false);
        reply(&mut events, "你好 123").await;
        send(&session, "echo two-gateways");
        reply(&mut events, "reply=two-gateways").await;
        session.request(Operation::List(".".into())).unwrap();
        wait(&mut events,|e| matches!(e,Event::Directory(d) if d.path=="/" && d.entries.iter().any(|f| f.name=="欢迎.txt"))).await;
        session.close();
        closed(&mut events).await.unwrap();
        timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap();
        target.wait_disconnected(i + 1).await;
        let (proxy, server) = fixture_entrance(&first, kind).await;
        let (_session, mut events) = route(proxy, true);
        let err = closed(&mut events).await.unwrap_err();
        assert!(format!("{err:#}").contains("指纹不匹配"), "{err:#}");
        assert!(!nexterm_session::retryable(&err));
        timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap();
        first.wait_disconnected((i + 1) * 2).await;
        second.wait_disconnected((i + 1) * 2).await;
        for peer in [&first, &second] {
            assert_eq!(peer.count("shell"), 0);
            assert_eq!(peer.count("sftp"), 0);
        }
        assert_eq!(first.count("direct-tcpip"), (i + 1) * 2);
        assert_eq!(second.count("begin_auth"), i + 1);
        assert_eq!(second.count("direct-tcpip"), i + 1);
        assert_eq!(target.count("connection"), i + 1);
        assert_eq!(target.count("shell"), i + 1);
        assert_eq!(target.count("sftp"), i + 1);
    }
}
