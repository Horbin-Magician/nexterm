use super::*;
use crate::network::{Proxy, ProxyKind, VaultItem};
use tempfile::tempdir;

fn profile(name: &str) -> Profile {
    Profile {
        id: ProfileId::new_v4(),
        name: name.into(),
        host: format!("{name}.example"),
        group: "工作/应用".into(),
        port: 22,
        user: "test".into(),
        auth: Method::Password,
        key_path: None,
    }
}
fn source(dir: &Path) -> ProfileBook {
    let bastion = profile("jump");
    let mut web = profile("www");
    let key = dir.join("private-local-only");
    fs::write(&key, "never open key material during backup").unwrap();
    web.auth = Method::Key;
    web.key_path = Some(key);
    let mut net = Network::default();
    let credential = ProfileId::new_v4();
    net.vault.insert(
        credential,
        VaultItem {
            label: "private vault label".into(),
            method: Method::Password,
        },
    );
    net.bind(&bastion, Some(credential)).unwrap();
    net.links.insert(
        bastion.id,
        Link {
            jump: None,
            proxy: Some(Proxy {
                kind: ProxyKind::Socks5,
                host: "proxy.example".into(),
                port: 3001,
            }),
        },
    );
    net.links.insert(
        web.id,
        Link {
            jump: Some(bastion.id),
            proxy: None,
        },
    );
    net.groups.insert(
        "工作".into(),
        Policy {
            timeout: Some(47),
            ..Default::default()
        },
    );
    let details = Details {
        tags: vec!["正式".into()],
        production: true,
        favorite: true,
        notes: "sensitive note".into(),
        ..Default::default()
    };
    ProfileBook::default()
        .commit(
            dir,
            Change::Batch(vec![
                Change::Save(bastion),
                Change::Save(web.clone()),
                Change::Network(Box::new(net)),
                Change::Details(web.id, details),
            ]),
        )
        .unwrap()
}

#[test]
fn authenticated_archive_preserves_routes_and_excludes_private_fields() {
    let src = tempdir().unwrap();
    let dst = tempdir().unwrap();
    let dir = dst.path();
    let a = source(src.path());
    let raw = toml::to_string(&Archive::from_book(&a)).unwrap();
    for private in [
        "private-local-only",
        "never open key",
        "private vault label",
        "sensitive note",
        "key_path",
        "bindings",
        "vault",
        "commands",
        "known_hosts",
    ] {
        assert!(!raw.contains(private));
    }
    fs::remove_file(src.path().join("private-local-only")).unwrap();
    let pass = "测试用独立备份口令";
    let file = dir.join("data.nxb");
    let two = dir.join("two.nxb");
    export(&a, &file, pass).unwrap();
    export(&a, &two, pass).unwrap();
    let body = fs::read(&file).unwrap();
    assert_ne!(body, fs::read(&two).unwrap());
    assert!(!String::from_utf8_lossy(&body).contains("jump.example"));
    assert!(export(&a, &file, pass).is_err());
    let empty = ProfileBook::default();
    assert!(open(&empty, &file, "other-value").is_err());
    let mut changed = body.clone();
    *changed.last_mut().unwrap() ^= 1;
    fs::write(&two, &changed).unwrap();
    assert!(open(&empty, &two, pass).is_err());
    changed[9] = 10;
    fs::write(&two, &changed).unwrap();
    assert!(open(&empty, &two, pass).is_err());
    assert!(!dir.join(FILENAME).exists());
    let import = open(&empty, &file, pass).unwrap();
    let original = import.review().unwrap();
    assert_eq!(original.counts.added, 2);
    original.commit(dir).unwrap();
    let b = ProfileBook::load(dir).unwrap();
    assert_eq!(b.version, 3);
    let jump = b.entries()[0].clone();
    let mut app = b.entries()[1].clone();
    assert_ne!(jump.id, a.entries()[0].id);
    assert_eq!(b.network.links[&app.id].jump, Some(jump.id));
    assert_eq!(b.network.resolve(&app).timeout, Some(47));
    assert!(b.details(app.id).production && b.details(app.id).favorite);
    assert_eq!(b.details(app.id).tags, vec!["正式"]);
    assert!(app.key_path.is_none() && app.auth == Method::Key);
    assert!(b.network.vault.is_empty() && b.network.reference(&jump).is_none());
    assert!(b.network.plan(&b, &app).is_err());
    assert!(b.commit(dir, Change::Save(app.clone())).is_err());
    let k = dir.join("new-key");
    fs::write(&k, "new reference").unwrap();
    app.key_path = Some(k);
    let c = b.commit(dir, Change::Save(app.clone())).unwrap();
    assert!(c.network.plan(&c, &app).is_err());
    let c = c.commit(dir, Change::Save(jump)).unwrap();
    let p = c.network.plan(&c, &app).unwrap();
    assert_eq!(p.hops.len(), 2);
    assert!(p.hops.iter().all(|h| h.imported));
    assert_eq!(p.proxy.unwrap().host, "proxy.example");
}

#[test]
fn preview_is_inert_replaces_only_reviewed_items_and_restores_exact_m4_snapshot() {
    let src = tempdir().unwrap();
    let dst = tempdir().unwrap();
    let dir = dst.path();
    let a = source(src.path());
    let legacy = ProfileBook::default()
        .commit(dir, Change::Save(profile("jump")))
        .unwrap();
    let original = fs::read(dir.join(FILENAME)).unwrap();
    let mut p = Import::new(&legacy, Archive::from_book(&a)).unwrap();
    assert_eq!(p.counts().skipped, 1);
    assert!(p.review().is_err(), "do not silently link to a skipped hop");
    p.choice(0, Choice::Rename).unwrap();
    let v = p.review().unwrap();
    assert_eq!(v.target.entries()[1].name, "jump (2)");
    assert_eq!(v.target.entries().len(), 3);
    drop(v);
    assert_eq!(fs::read(dir.join(FILENAME)).unwrap(), original);
    p.choice(0, Choice::Replace).unwrap();
    let v = p.review().unwrap();
    assert_eq!(v.counts.replaced, 1);
    let copy = v.local_copy().unwrap().to_owned();
    let current = v.commit(dir).unwrap();
    assert_eq!(current.entries().len(), 2);
    assert_eq!(fs::read(dir.join(&copy)).unwrap(), original);
    assert!(Rollback::load(dir, "../profiles.toml").is_err());
    let saved = Rollback::load(dir, &copy).unwrap();
    assert_eq!(saved.version(), 1);
    let new = fs::read(dir.join(FILENAME)).unwrap();
    saved.commit(&current, dir).unwrap();
    assert_eq!(original, fs::read(dir.join(FILENAME)).unwrap());
    assert!(
        Rollback::available(dir)
            .unwrap()
            .iter()
            .any(|f| fs::read(dir.join(f)).unwrap() == new)
    );
}

#[test]
fn concurrent_change_failed_backup_and_unknown_versions_leave_original_untouched() {
    let src = tempdir().unwrap();
    let dst = tempdir().unwrap();
    let dir = dst.path();
    let a = source(src.path());
    let local = ProfileBook::default()
        .commit(dir, Change::Save(profile("local")))
        .unwrap();
    let p = Import::new(&local, Archive::from_book(&a)).unwrap();
    let v = p.review().unwrap();
    let path = dir.join(v.local_copy().unwrap());
    fs::create_dir(&path).unwrap();
    let original = fs::read(dir.join(FILENAME)).unwrap();
    assert!(v.commit(dir).is_err());
    assert_eq!(fs::read(dir.join(FILENAME)).unwrap(), original);
    let pending = p.review().unwrap();
    local.commit(dir, Change::Save(profile("recent"))).unwrap();
    let original = fs::read(dir.join(FILENAME)).unwrap();
    assert!(pending.commit(dir).is_err());
    assert_eq!(fs::read(dir.join(FILENAME)).unwrap(), original);
    let mut bad = Archive::from_book(&a);
    bad.version = 88;
    assert!(Import::new(&local, bad).is_err());
    let mut cyclic = Archive::from_book(&a);
    cyclic.sessions[0].link = Some(Link {
        jump: Some(cyclic.sessions[1].id),
        proxy: None,
    });
    assert!(Import::new(&local, cyclic).is_err());
}

#[test]
fn frozen_profile_fixtures_load_without_writes_or_losing_dependencies() {
    for (version, fixture) in [
        (
            1,
            include_str!("../../../../../tests/fixtures/profiles/v1.toml"),
        ),
        (
            2,
            include_str!("../../../../../tests/fixtures/profiles/v2.toml"),
        ),
        (
            3,
            include_str!("../../../../../tests/fixtures/profiles/v3.toml"),
        ),
    ] {
        let tmp = tempdir().unwrap();
        let path = tmp.path().join(FILENAME);
        fs::write(&path, fixture).unwrap();
        let book = ProfileBook::load(tmp.path()).unwrap();
        assert_eq!(book.version, version);
        let server = &book.entries()[0];
        assert_eq!(server.name, "测试主机");
        assert_eq!(book.network.pending(server.id), version == 3);
        if version >= 2 {
            let jump = &book.entries()[1];
            assert_eq!(book.network.links[&server.id].jump, Some(jump.id));
            assert_eq!(book.network.resolve(server).timeout, Some(40));
            assert!(book.details(server.id).production);
            assert_eq!(book.network.plan(&book, server).is_ok(), version == 2);
        }
        Archive::from_book(&book).validate().unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), fixture);
        assert!(Rollback::available(tmp.path()).unwrap().is_empty());
    }
}
