use nexterm_session::{
    network::{Link, Network, Policy, Proxy, ProxyKind, VaultItem},
    profile::{Change, Method, Profile, ProfileBook, ProfileId},
};
use std::{fs, time::Duration};

fn server(name: &str) -> Profile {
    Profile {
        id: ProfileId::new_v4(),
        name: name.into(),
        group: "work/field/site".into(),
        host: format!("{name}.example"),
        port: 2222,
        user: "user".into(),
        auth: Method::Password,
        key_path: None,
    }
}

#[test]
fn inherited_settings_allow_individual_clears_and_bound_retries() {
    let mut network = Network::default();
    let p = server("alpha");
    network.default.timeout = Some(12);
    network.default.max_misses = Some(5);
    network.groups.insert(
        "work".into(),
        Policy {
            timeout: Some(11),
            retries: Some(3),
            ..Default::default()
        },
    );
    network.groups.insert(
        "work/field".into(),
        Policy {
            timeout: Some(30),
            ..Default::default()
        },
    );
    network.sessions.insert(
        p.id,
        Policy {
            keepalive: Some(0),
            backoff: Some(90),
            ..Default::default()
        },
    );
    let policy = network.resolve(&p);
    assert_eq!(policy.timeout, Some(30));
    assert_eq!(policy.max_misses, Some(5));
    assert_eq!(policy.keepalive, Some(0));
    assert_eq!(
        (0..5)
            .filter_map(|n| policy.delay(n))
            .map(|d| d.as_secs())
            .collect::<Vec<_>>(),
        vec![90, 180, 300]
    );
    network.groups.clear();
    assert_eq!(network.resolve(&p).limit(), Duration::from_secs(12));
    assert_eq!(network.resolve(&p).delay(0), None);
    network.sessions.get_mut(&p.id).unwrap().retries = Some(11);
    assert!(network.validate(&[p]).is_err());
}

#[test]
fn jumps_are_checked_atomically_and_cannot_be_removed_silently() {
    let dir = tempfile::tempdir().unwrap();
    let a = server("a");
    let b = server("b");
    let c = server("c");
    let mut network = Network::default();
    network.links.insert(
        c.id,
        Link {
            jump: Some(b.id),
            proxy: None,
        },
    );
    network.links.insert(
        b.id,
        Link {
            jump: Some(a.id),
            proxy: None,
        },
    );
    network.links.insert(
        a.id,
        Link {
            jump: None,
            proxy: Some(Proxy {
                kind: ProxyKind::Socks5,
                host: "::1".into(),
                port: 1080,
            }),
        },
    );
    let book = ProfileBook::default()
        .commit(
            dir.path(),
            Change::Batch(vec![
                Change::Save(a.clone()),
                Change::Save(b.clone()),
                Change::Save(c.clone()),
                Change::Network(Box::new(network.clone())),
            ]),
        )
        .unwrap();
    let bytes = fs::read(dir.path().join("profiles.toml")).unwrap();
    let plan = book.network.plan(&book, &c).unwrap();
    assert_eq!(
        plan.describe(),
        "SOCKS5 [::1]:1080 → user@a.example:2222 → user@b.example:2222 → user@c.example:2222"
    );
    network.links.insert(
        a.id,
        Link {
            jump: Some(c.id),
            proxy: None,
        },
    );
    assert!(
        book.commit(dir.path(), Change::Network(Box::new(network)))
            .is_err()
    );
    assert!(book.commit(dir.path(), Change::Delete(b.id)).is_err());
    assert_eq!(bytes, fs::read(dir.path().join("profiles.toml")).unwrap());
    let loaded = ProfileBook::load(dir.path()).unwrap();
    assert_eq!(book.network, loaded.network);
    assert_eq!(plan.hops.len(), 3);
}

#[test]
fn changing_an_account_revokes_only_its_own_grant() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = server("alpha");
    let b = server("beta");
    let mut network = Network::default();
    let credential = ProfileId::new_v4();
    network.vault.insert(
        credential,
        VaultItem {
            label: "测试".into(),
            method: Method::Password,
        },
    );
    network.bind(&a, Some(credential)).unwrap();
    network.bind(&b, Some(credential)).unwrap();
    let book = ProfileBook::default()
        .commit(
            dir.path(),
            Change::Batch(vec![
                Change::Save(a.clone()),
                Change::Save(b.clone()),
                Change::Network(Box::new(network)),
            ]),
        )
        .unwrap();
    assert_eq!(book.network.users(credential).count(), 2);
    a.user = "other".into();
    assert_eq!(book.network.reference(&a), None);
    let mut book = book.commit(dir.path(), Change::Save(a.clone())).unwrap();
    a.user = "user".into();
    assert_eq!(book.network.reference(&a), None);
    assert_eq!(book.network.reference(&b), Some(credential));
    book.network.forget(credential);
    assert_eq!(book.network.reference(&b), None);
}

#[test]
fn config_preview_is_inert_and_conflicts_never_overwrite() {
    use nexterm_session::import::parse;
    let root = tempfile::tempdir().unwrap();
    let book = ProfileBook::default()
        .commit(root.path(), Change::Save(server("gate")))
        .unwrap();
    let original = fs::read(root.path().join("profiles.toml")).unwrap();
    let raw = r#"
    Host gate
        HostName = gateway.example
        User admin
        Port 2222
        IdentityFile "~/测试 目录/missing"
    Host Gate
        Port 2022
    Host managed
        HostName [::1]
        ProxyJump gate
    Host do-not-run
        ProxyCommand echo NEVER-EXECUTE
    Match exec "touch should-not-exist"
        User bad
    Host *
        User test
        ServerAliveInterval 30
        Include ~/extra
    "#;
    let mut preview = parse(raw, &book, root.path(), "").unwrap();
    assert_eq!(preview.entries.len(), 2);
    assert_eq!(preview.entries[0].profile.name, "gate");
    assert_eq!(preview.entries[0].profile.port, 2222);
    assert!(preview.entries[0].conflict && !preview.entries[0].selected);
    assert_eq!(
        preview.entries[0].profile.key_path,
        Some(root.path().join("测试 目录/missing"))
    );
    assert_eq!(preview.entries[1].profile.address(), "test@[::1]");
    let warnings = preview.warnings.join(" ");
    for item in ["重复", "Match", "Include", "ProxyCommand", "已存在"] {
        assert!(warnings.contains(item))
    }
    assert!(!warnings.contains("NEVER-EXECUTE"));
    assert!(preview.changes(&book).is_err());
    assert_eq!(
        fs::read(root.path().join("profiles.toml")).unwrap(),
        original
    );
    preview.entries[0].selected = true;
    preview.entries[0].use_key = false;
    preview.entries[0].use_policy = false;
    let updated = book
        .commit(root.path(), preview.changes(&book).unwrap())
        .unwrap();
    assert_eq!(updated.entries().len(), 3);
    assert_eq!(&updated.entries()[0], &book.entries()[0]);
    let plan = updated
        .network
        .plan(&updated, &updated.entries()[2])
        .unwrap();
    assert_eq!(plan.describe(), "admin@gateway.example:2222 → test@[::1]");
    assert_eq!(plan.hops[0].policy.keepalive, Some(20));
    assert_eq!(plan.hops[1].policy.keepalive, Some(30));
    assert!(plan.hops[0].profile.key_path.is_none());
    assert!(!root.path().join("known_hosts").exists());
    assert!(!root.path().join("should-not-exist").exists());
}
