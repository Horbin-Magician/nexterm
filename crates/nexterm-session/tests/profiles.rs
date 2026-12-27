use std::fs;

use nexterm_session::{
    Auth, Trust,
    profile::{Change, FILENAME, Method, Profile, ProfileBook, ProfileId},
};
use tempfile::tempdir;

fn server(name: &str) -> Profile {
    Profile {
        id: ProfileId::new_v4(),
        name: name.into(),
        group: "开发".into(),
        host: "demo.example.org".into(),
        user: "alex".into(),
        port: 2222,
        auth: Method::Password,
        key_path: None,
    }
}

#[test]
fn add_edit_reopen_delete_identifies_profiles_independently_of_the_name() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let mut web = server("应用");
    let db = server("应用");
    let book = ProfileBook::load(dir).unwrap();
    assert!(book.entries().is_empty());
    assert!(!dir.join(FILENAME).exists());
    let book = book.commit(dir, Change::Save(web.clone())).unwrap();
    let book = book.commit(dir, Change::Save(db.clone())).unwrap();
    web.name = "测试环境 · Web".into();
    web.group = "测试".into();
    web.host = "2001:db8::1".into();
    book.commit(dir, Change::Save(web.clone())).unwrap();
    let book = ProfileBook::load(dir).unwrap();
    assert_eq!(book.entries().len(), 2);
    assert_eq!(book.get(db.id), Some(&db));
    assert_eq!(book.get(web.id), Some(&web));
    assert_eq!(web.address(), "alex@[2001:db8::1]:2222");
    assert_eq!(book.filtered("测试 WEB alEX 2222"), [&web]);
    assert_eq!(book.filtered("demo.example.org"), [&db]);
    assert!(book.filtered("no such host").is_empty());
    let book = book.commit(dir, Change::Delete(web.id)).unwrap();
    assert!(book.commit(dir, Change::Delete(web.id)).is_err());
    assert_eq!(ProfileBook::load(dir).unwrap().entries(), &[db]);
}

#[test]
fn configuration_never_contains_authentication_secrets_or_key_contents() {
    let dir = tempdir().unwrap();
    let dir = dir.path();
    let password = server("分析");
    let mut key = server("部署");
    let key_path = dir.join("私钥 01");
    fs::write(&key_path, "dummy-private-data").unwrap();
    key.auth = Method::Key;
    key.key_path = Some(key_path.clone());
    let pass = "only-in-memory-pass";
    let config = |profile: &Profile| {
        profile
            .connection(
                pass.to_owned().into(),
                Trust::KnownHosts(dir.join("known_hosts")),
            )
            .unwrap()
    };
    assert!(matches!(
        config(&key).auth,
        Auth::Key {
            passphrase: Some(_),
            ..
        }
    ));
    assert!(matches!(config(&password).auth, Auth::Password(_)));
    let book = ProfileBook::load(dir)
        .unwrap()
        .commit(dir, Change::Save(password.clone()))
        .unwrap();
    book.commit(dir, Change::Save(key.clone())).unwrap();
    let raw = fs::read_to_string(dir.join(FILENAME)).unwrap();
    assert!(raw.contains("schema_version = 1"));
    assert!(raw.contains("私钥 01"));
    for forbidden in [
        pass,
        "passphrase",
        "dummy-private-data",
        "password =",
        "secret",
    ] {
        assert!(!raw.contains(forbidden));
    }
    let saved = ProfileBook::load(dir).unwrap();
    assert_eq!(saved.get(key.id), Some(&key));
    let saved = saved.commit(dir, Change::Delete(key.id)).unwrap();
    assert_eq!(fs::read_to_string(key_path).unwrap(), "dummy-private-data");
    assert!(saved.get(password.id).is_some());
}

#[test]
fn secrets_unknown_versions_and_duplicate_ids_fail_closed_without_rewriting() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let path = dir.join(FILENAME);
    ProfileBook::default()
        .commit(dir, Change::Save(server("测试")))
        .unwrap();
    let raw = fs::read_to_string(&path).unwrap();
    let (_, item) = raw.split_once("[[profiles]]").unwrap();
    for invalid in [
        String::new(),
        "schema_version = 1\nmissing = 'sensitive-value'".into(),
        format!("{raw}\npassword = 'sensitive-value'\n"),
        raw.replace("schema_version = 1", "schema_version = 5"),
        format!("{raw}\n[[profiles]]{item}"),
        raw.replace("port = 2222", "port = 0"),
    ] {
        fs::write(&path, &invalid).unwrap();
        let error = ProfileBook::load(dir).err().expect("expected invalid file");
        assert!(!format!("{error:#}").contains("sensitive-value"));
        assert!(
            ProfileBook::default()
                .commit(dir, Change::Save(server("新")))
                .is_err()
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
    }
}

#[test]
fn concurrent_writers_and_stale_deletes_keep_the_latest_version() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let profile = server("工作站");
    let first = ProfileBook::default()
        .commit(dir, Change::Save(profile.clone()))
        .unwrap();
    let second = ProfileBook::load(dir).unwrap();
    let mut updated = profile.clone();
    updated.user = "new-user".into();
    first.commit(dir, Change::Save(updated.clone())).unwrap();
    let raw = fs::read(dir.join(FILENAME)).unwrap();
    assert!(second.commit(dir, Change::Delete(profile.id)).is_err());
    assert!(second.commit(dir, Change::Save(server("旧窗口"))).is_err());
    let fresh = ProfileBook::load(dir).unwrap();
    assert_eq!(fresh.entries(), &[updated]);
    let lock = fs::OpenOptions::new()
        .write(true)
        .read(true)
        .open(dir.join("profiles.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    assert!(fresh.commit(dir, Change::Delete(profile.id)).is_err());
    assert_eq!(fs::read(dir.join(FILENAME)).unwrap(), raw);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
}

#[test]
fn invalid_targets_and_missing_keys_do_not_replace_the_previous_file() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let mut item = server("SSH");
    let book = ProfileBook::default()
        .commit(dir, Change::Save(item.clone()))
        .unwrap();
    let raw = fs::read(dir.join(FILENAME)).unwrap();
    for bad in [
        "",
        "ssh://server",
        "host:22",
        "a b",
        "../dir",
        "-",
        "host\nx",
    ] {
        item.host = bad.into();
        assert!(item.validate().is_err());
    }
    item.host = "localhost".into();
    item.port = 0;
    assert!(item.validate().is_err());
    item.port = 22;
    item.user = " ".into();
    assert!(item.validate().is_err());
    item.user = "dev".into();
    item.auth = Method::Key;
    assert!(item.validate().is_err());
    let path = dir.join("key");
    item.key_path = Some(path.clone());
    assert!(book.commit(dir, Change::Save(item.clone())).is_err());
    fs::write(&path, "").unwrap();
    assert!(book.commit(dir, Change::Save(item.clone())).is_err());
    assert_eq!(fs::read(dir.join(FILENAME)).unwrap(), raw);
    fs::write(&path, "placeholder").unwrap();
    book.commit(dir, Change::Save(item.clone())).unwrap();
    fs::remove_file(path).unwrap();
    let loaded = ProfileBook::load(dir).unwrap();
    assert_eq!(loaded.get(item.id), Some(&item));
    assert!(loaded.commit(dir, Change::Delete(item.id)).is_ok());
}

#[test]
fn metadata_upgrade_preserves_v1_and_batch_changes_are_atomic() {
    use nexterm_session::profile::Details;
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let a = server("a");
    let b = server("b");
    let before = ProfileBook::default()
        .commit(
            dir,
            Change::Batch(vec![Change::Save(a.clone()), Change::Save(b.clone())]),
        )
        .unwrap();
    let v1 = fs::read(dir.join(FILENAME)).unwrap();
    let mut info = Details {
        tags: vec!["backend".into(), "蓝色".into()],
        notes: "广州".into(),
        production: true,
        pinned: true,
        ..Default::default()
    };
    let next = before
        .commit(dir, Change::Details(b.id, info.clone()))
        .unwrap();
    assert_eq!(next.filtered("BACKEND 广州 蓝色"), [&b]);
    assert_eq!(next.filtered(""), [&b, &a]);
    let backup = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .find(|e| e.path().extension().is_some_and(|x| x == "bak"))
        .unwrap();
    assert_eq!(fs::read(backup.path()).unwrap(), v1);
    let loaded = ProfileBook::load(dir).unwrap();
    assert_eq!(loaded.details(b.id), &info);
    let v2 = fs::read(dir.join(FILENAME)).unwrap();
    assert!(before.commit(dir, Change::Delete(a.id)).is_err());
    assert!(
        loaded
            .commit(
                dir,
                Change::Batch(vec![Change::Delete(a.id), Change::Delete(a.id)])
            )
            .is_err()
    );
    assert_eq!(fs::read(dir.join(FILENAME)).unwrap(), v2);
    info.pinned = false;
    let moved = loaded
        .commit(
            dir,
            Change::Batch(vec![
                Change::Details(b.id, info),
                Change::Move {
                    id: b.id,
                    group: a.group.clone(),
                    before: Some(a.id),
                },
            ]),
        )
        .unwrap();
    assert_eq!(moved.filtered(""), [&b, &a]);
    let moved = moved
        .commit(
            dir,
            Change::Move {
                id: b.id,
                group: "研发/服务/蓝色".into(),
                before: None,
            },
        )
        .unwrap();
    assert_eq!(moved.filtered("研发/服务/蓝色")[0].id, b.id);
}
