use super::*;
use nexterm_session::{
    network::{Node, Plan, Policy},
    profile::{Method, Profile, ProfileId},
    tunnel::{Destination, Kind, Spec, Stage, Status, Tunnel},
};
use std::net::SocketAddr;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

fn plan(peer: &Peer) -> Plan {
    let config = peer.config();
    let profile = Profile {
        id: ProfileId::new_v4(),
        name: "Test".into(),
        group: String::new(),
        host: config.host,
        port: config.port,
        user: config.user,
        auth: Method::Key,
        key_path: Some(peer.path("client_key")),
    };
    Plan {
        hops: vec![Node {
            imported: false,
            profile,
            reference: None,
            policy: Policy {
                retries: Some(3),
                backoff: Some(1),
                ..Policy::DEFAULTS
            },
        }],
        proxy: None,
    }
}
fn spec(kind: Kind) -> Spec {
    Spec {
        name: "Test".into(),
        kind,
        listen: "127.0.0.1:0".parse().unwrap(),
        restore: false,
    }
}
fn launch(p: &Peer, config: Spec) -> Tunnel {
    config
        .start(&Handle::current(), plan(p), p.config().trust, None)
        .unwrap()
        .0
}
async fn wait_stage(t: &mut Tunnel, expected: impl Fn(Stage) -> bool) -> Status {
    timeout(Duration::from_secs(12), async {
        loop {
            let value = t.status.borrow_and_update().clone();
            if expected(value.stage) {
                return value;
            }
            assert!(!value.stage.ended(), "unexpected end {value:?}");
            t.status.changed().await.unwrap();
        }
    })
    .await
    .unwrap()
}
async fn address(t: &mut Tunnel) -> SocketAddr {
    let s = wait_stage(t, |s| matches!(s, Stage::Listening(_))).await;
    assert_eq!(s.verified, 1);
    let Stage::Listening(a) = s.stage else {
        unreachable!()
    };
    assert!(a.ip().is_loopback() && a.port() > 0);
    a
}
async fn stop(t: &mut Tunnel, addr: SocketAddr) {
    t.stop();
    wait_stage(t, |s| s == Stage::Stopped).await;
    assert!(!t.live());
    assert_eq!(t.traffic().active, 0);
    timeout(Duration::from_secs(3), async {
        while TcpStream::connect(addr).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap();
}
async fn destination(p: &Peer) -> Destination {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    fs::write(p.path("allow-jump"), format!("127.0.0.1 {port}")).unwrap();
    tokio::spawn(async move {
        while let Ok((mut tcp, _)) = socket.accept().await {
            tokio::spawn(async move {
                let (mut r, mut w) = tcp.split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    Destination {
        host: "127.0.0.1".into(),
        port,
    }
}
async fn echo(stream: &mut TcpStream) {
    let input = (0..155_000).map(|n| (n % 253) as u8).collect::<Vec<_>>();
    timeout(Duration::from_secs(5), async {
        stream.write_all(&input).await.unwrap();
        let mut back = vec![0; input.len()];
        stream.read_exact(&mut back).await.unwrap();
        assert!(input == back);
    })
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn tunnel_local_and_remote_transfer_on_independent_connections() {
    let p = Peer::start(false);
    let dst = destination(&p).await;
    fs::write(p.path("allow-remote"), "").unwrap();
    let (session, mut events) = p.connect().await;
    let mut local = launch(&p, spec(Kind::Local(dst.clone())));
    let mut remote = launch(&p, spec(Kind::Remote(dst)));
    let (a, b) = tokio::join!(address(&mut local), address(&mut remote));
    assert_ne!(a, b);
    session.close();
    closed(&mut events).await.unwrap();
    let mut one = TcpStream::connect(a).await.unwrap();
    let mut two = TcpStream::connect(b).await.unwrap();
    tokio::join!(echo(&mut one), echo(&mut two));
    for tunnel in [&local, &remote] {
        let traffic = tunnel.traffic();
        assert_eq!(traffic.active, 1);
        assert_eq!(traffic.accepted, 1);
        assert_eq!((traffic.sent, traffic.received), (155000, 155000));
    }
    assert_eq!(p.count("direct-tcpip"), 1);
    assert_eq!(p.count("remote-tcpip"), 1);
    assert_eq!(p.count("shell"), 1);
    stop(&mut remote, b).await;
    echo(&mut one).await;
    stop(&mut local, a).await;
    p.wait_disconnected(3).await;
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn tunnel_dynamic_connect_and_listener_guards() {
    let p = Peer::start(false);
    let dst = destination(&p).await;
    let rt = Handle::current();
    let mut config = spec(Kind::Dynamic);
    config.listen = "0.0.0.0:0".parse().unwrap();
    assert!(config.start(&rt, plan(&p), p.config().trust, None).is_err());
    assert!(
        config
            .start(
                &rt,
                plan(&p),
                p.config().trust,
                Some("0.0.0.0:5555".parse().unwrap())
            )
            .is_err()
    );
    assert!(!p.path("events").exists());
    let mut t = launch(&p, spec(Kind::Dynamic));
    let addr = address(&mut t).await;
    let mut collision = spec(Kind::Dynamic);
    collision.listen = addr;
    let mut other = launch(&p, collision);
    assert!(
        wait_stage(&mut other, |s| s == Stage::Failed)
            .await
            .warning
            .is_some()
    );
    let mut denied = launch(&p, spec(Kind::Remote(dst.clone())));
    assert!(
        wait_stage(&mut denied, |s| s == Stage::Failed)
            .await
            .warning
            .is_some()
    );
    for (cmd, expected) in [(2, 7), (3, 7), (1, 0)] {
        let mut sock = TcpStream::connect(addr).await.unwrap();
        sock.write_all(&[5, 1, 0]).await.unwrap();
        assert_eq!(sock.read_u16().await.unwrap(), 0x0500);
        let mut bytes = vec![5, cmd, 0, 3, 9];
        bytes.extend_from_slice(b"127.0.0.1");
        bytes.extend_from_slice(&dst.port.to_be_bytes());
        sock.write_all(&bytes).await.unwrap();
        let mut response = [0; 10];
        sock.read_exact(&mut response).await.unwrap();
        assert_eq!(response[..2], [5, expected]);
        if cmd == 1 {
            echo(&mut sock).await;
        }
    }
    assert_eq!(p.count("direct-tcpip"), 1);
    assert_eq!(p.count("shell"), 0);
    stop(&mut t, addr).await;
    p.wait_disconnected(3).await;
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn tunnel_backoff_releases_port_and_changed_trust_stops_restore() {
    let p = Peer::start(false);
    fs::write(p.path("watch-network"), "").unwrap();
    let address_tag = format!("[127.0.0.1]:{}", p.read("port"));
    fs::write(
        p.path("known_hosts"),
        format!("{address_tag} {}", p.read("server_key.pub")),
    )
    .unwrap();
    let mut config = spec(Kind::Dynamic);
    config.restore = true;
    let (mut t, _) = config
        .start(
            &Handle::current(),
            plan(&p),
            Trust::KnownHosts(p.path("known_hosts")),
            None,
        )
        .unwrap();
    let addr = address(&mut t).await;
    fs::write(p.path("reset-network"), "").unwrap();
    wait_stage(&mut t, |s| matches!(s, Stage::Backoff(1))).await;
    assert!(TcpStream::connect(addr).await.is_err());
    let _ = address(&mut t).await;
    assert_eq!(p.count("authenticated"), 2);
    let changed = format!("{address_tag} {}", p.read("client_key.pub"));
    fs::write(p.path("known_hosts"), &changed).unwrap();
    fs::write(p.path("reset-network"), "").unwrap();
    let failure = wait_stage(&mut t, |s| s == Stage::Failed).await;
    assert_eq!(failure.retries, 2, "{failure:?}");
    assert_eq!(p.count("connection"), 3);
    assert_eq!(p.count("authenticated"), 2);
    assert_eq!(p.read("known_hosts"), changed);
    p.wait_disconnected(3).await;
}
