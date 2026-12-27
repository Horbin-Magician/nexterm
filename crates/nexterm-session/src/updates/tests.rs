use super::*;
use crate::CancellationToken;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Write as _};
use tempfile::{NamedTempFile, tempdir};
use tokio::sync::watch;

const FILE: &[u8] = b"test fixture, never install";
fn digest(s: &[u8]) -> String {
    hex(&Sha256::digest(s))
}

fn assets(bad: bool) -> (Value, Vec<u8>, Vec<u8>) {
    let (platform, ext) = catalog::platform().unwrap();
    let file = format!("Nexterm-1.0.0-{platform}.{ext}");
    let manifest = format!("Nexterm-1.0.0-{platform}.json");
    let data=json!({
        "name":"Nexterm","version":"1.0.0","platform":platform,"commit":"ab".repeat(20),
        "files":{file.clone():{"size":FILE.len(),"sha256":if bad {digest(b"wrong")} else {digest(FILE)}}}
    }).to_string().into_bytes();
    let sums = format!("{}  {file}\n{}  {manifest}\n", digest(FILE), digest(&data)).into_bytes();
    let asset = |name: &str, raw: &[u8]| {
        json!({
            "state":"uploaded","name":name,"size":raw.len(),"digest":format!("sha256:{}",digest(raw)),
            "browser_download_url":format!("{RELEASES}/download/v1.0.0/{name}")
        })
    };
    let response = json!({
        "tag_name":"v1.0.0","html_url":format!("{RELEASES}/tag/v1.0.0"),"draft":false,"prerelease":false,
        "body":"Notes\n\u{202e}\u{001b}safe",
        "assets":[asset(&file,FILE),asset(&manifest,&data),asset("SHA256SUMS",&sums)]
    });
    (response, sums, data)
}
fn parse(v: &Value) -> Result<Release> {
    catalog::parse(v.to_string().as_bytes())
}
#[test]
fn never_check_unless_enabled_and_due() {
    let mut options = Options::default();
    assert!(!options.due(u64::MAX));
    options.automatic = true;
    options.checked = 90000;
    assert!(!options.due(90001));
    assert!(options.due(180000));
    options.later = 250000;
    assert!(!options.due(180000));
    assert!(options.due(250000));
    options.automatic = false;
    assert!(!options.due(u64::MAX));
}

#[test]
fn reject_ambiguous_releases_and_untrusted_origins() {
    let (meta, sums, data) = assets(false);
    let release = parse(&meta).unwrap();
    assert!(release.newer());
    assert_eq!(release.notes(), "Notes\nsafe");
    release.validate(&sums, &data).unwrap();
    assert!(release.validate(&sums, b"bad").is_err());
    let (contradictory, sums, data) = assets(true);
    assert!(
        parse(&contradictory)
            .unwrap()
            .validate(&sums, &data)
            .is_err()
    );
    for (path, wrong) in [
        (
            "/assets/0/browser_download_url",
            json!("https://unrelated.invalid/demo"),
        ),
        ("/assets/0/digest", Value::Null),
        ("/assets/0/state", json!("new")),
        ("/assets/0/size", json!(2_000_000_000)),
        ("/draft", json!(true)),
        ("/prerelease", json!(true)),
        ("/tag_name", json!("v1.0.0-rc.2")),
        ("/tag_name", json!("v1.0.0/../other")),
        ("/html_url", json!("https://unrelated.invalid/")),
    ] {
        let mut m = meta.clone();
        *m.pointer_mut(path).unwrap() = wrong;
        assert!(parse(&m).is_err(), "{path}");
    }
    assert!(cdn(&Url::parse(
        "https://release-assets.githubusercontent.com/file"
    )
    .unwrap()));
    for url in [
        "http://objects.githubusercontent.com/file",
        "https://objects.githubusercontent.com:444/file",
        "https://user@objects.githubusercontent.com/file",
        "https://objects.githubusercontent.com.unrelated.invalid/file",
    ] {
        assert!(!cdn(&Url::parse(url).unwrap()));
    }
}

#[test]
fn stage_requires_verified_bytes_no_overwrite_recheck_after_tampering() {
    let (meta, _, _) = assets(false);
    let r = parse(&meta).unwrap();
    let root = tempdir().unwrap();
    let file = root.path().join(r.filename());
    let stage = |contents: &[u8], cancel: bool| {
        let token = crate::CancellationToken::new();
        if cancel {
            token.cancel()
        }
        let mut tmp = NamedTempFile::new_in(root.path()).unwrap();
        tmp.write_all(contents).unwrap();
        download::finish(tmp, r.clone(), token)
    };
    assert!(stage(&FILE[..8], false).is_err());
    assert!(stage(&[0; FILE.len()], false).is_err());
    assert!(stage(FILE, true).is_err());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    let pkg = stage(FILE, false).unwrap();
    pkg.recheck().unwrap();
    assert_eq!(pkg.path(), file);
    fs::write(&file, vec![1; FILE.len()]).unwrap();
    assert!(pkg.recheck().is_err());
    assert!(stage(FILE, false).is_err());
    assert_eq!(fs::read(file).unwrap(), vec![1; FILE.len()]);
}

// Serve only synthetic bytes on loopback. No override of the public
// release URL, HTTPS policy or approved origins is available in the app.
#[tokio::test]
async fn interrupted_or_cancelled_response_leaves_no_package_and_retry_works() {
    use std::time::Duration;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };
    let root = tempdir().unwrap();
    let mut release = parse(&assets(false).0).unwrap();
    let contents = vec![42u8; 1024 * 1024];
    release.installer.size = contents.len() as u64;
    release.installer.digest = Some(format!("sha256:{}", digest(&contents)));
    let name = root.path().join(release.filename());
    let client = Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .build()
        .unwrap();
    for mode in ["interrupted", "stalled", "complete"] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let url = format!("http://{}/fixture", listener.local_addr().unwrap());
        let (resume, pause) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(stream);
            loop {
                let mut line = String::new();
                assert!(stream.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
            }
            let stream = stream.get_mut();
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 1048576\r\nConnection: close\r\n\r\n",
                )
                .await
                .unwrap();
            stream.write_all(&vec![42u8; 600 * 1024]).await.unwrap();
            if mode == "stalled" {
                pause.await.unwrap();
            }
            if mode == "complete" {
                stream.write_all(&vec![42u8; 424 * 1024]).await.unwrap();
            }
        });
        let stop = CancellationToken::new();
        let (progress, mut receiver) = watch::channel(0u64);
        let response = async { Ok(client.get(url).send().await?) };
        let transfer = release.stage(root.path(), progress, stop.clone(), response);
        let watch = async {
            receiver.changed().await.unwrap();
            assert!(*receiver.borrow() >= 512 * 1024);
            if mode == "stalled" {
                assert!(!name.exists());
                stop.cancel();
            }
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(transfer, watch)
        })
        .await
        .expect("download should terminate even if server stalls");
        if mode == "stalled" {
            resume.send(()).unwrap();
        }
        server.await.unwrap();
        if mode == "complete" {
            let package = result.unwrap();
            package.recheck().unwrap();
            assert_eq!(fs::read(&name).unwrap(), contents);
        } else {
            assert!(result.is_err());
            assert!(!name.exists());
            assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
        }
    }
}

#[test]
fn install_handoff_needs_a_checkpoint_and_can_restore_the_previous_schema() {
    use crate::profile::{ProfileBook, backup::Rollback};
    const LEGACY: &[u8] = include_bytes!("../../../../tests/fixtures/profiles/v1.toml");
    const MIGRATED: &[u8] = include_bytes!("../../../../tests/fixtures/profiles/v3.toml");
    let config = tempdir().unwrap();
    let root = tempdir().unwrap();
    let dir = config.path();
    let target = dir.join("profiles.toml");
    fs::write(&target, LEGACY).unwrap();
    let mut tmp = NamedTempFile::new_in(root.path()).unwrap();
    tmp.write_all(FILE).unwrap();
    let package = download::finish(
        tmp,
        parse(&assets(false).0).unwrap(),
        CancellationToken::new(),
    )
    .unwrap();
    assert!(
        package.prepare_to_open(&target).is_err(),
        "invalid configuration directory"
    );
    fs::write(package.path(), vec![0; FILE.len()]).unwrap();
    assert!(package.prepare_to_open(dir).is_err());
    assert!(Rollback::available(dir).unwrap().is_empty());
    assert_eq!(fs::read(&target).unwrap(), LEGACY);
    fs::write(package.path(), FILE).unwrap();
    package.prepare_to_open(dir).unwrap();
    let copies = Rollback::available(dir).unwrap();
    assert_eq!(copies.len(), 1);
    assert_eq!(fs::read(&target).unwrap(), LEGACY);
    // Simulate a subsequent migration followed by an aborted upgrade.
    fs::write(&target, MIGRATED).unwrap();
    let current = ProfileBook::load(dir).unwrap();
    let old = Rollback::load(dir, &copies[0]).unwrap();
    old.commit(&current, dir).unwrap();
    assert_eq!(fs::read(&target).unwrap(), LEGACY);
    assert!(!ProfileBook::load(dir).unwrap().entries().is_empty());
    assert!(
        Rollback::available(dir)
            .unwrap()
            .iter()
            .any(|copy| fs::read(dir.join(copy)).unwrap() == MIGRATED)
    );
}

#[tokio::test]
#[ignore = "opt-in HTTPS check of the official latest release"]
async fn official_latest() {
    let latest = check().await.unwrap();
    // The tag workflow knows the exact SHA256SUMS that passed verification.
    // A missing release, stale CDN response or repackaged tag must fail it.
    if let Ok(expected) = std::env::var("NEXTERM_TEST_SUMS_SHA256") {
        let published = latest.as_ref().expect("published release not visible");
        assert_eq!(published.version(), env!("CARGO_PKG_VERSION"));
        assert_eq!(published.sums.sha().unwrap(), expected);
    }
    if let Some(release) = latest {
        // Verify a real installer even when the published tag is the
        // current build. Use a disposable directory and never launch it.
        let root = tempdir().unwrap();
        let (progress, rx) = watch::channel(0u64);
        let package = release
            .stage(
                root.path(),
                progress,
                CancellationToken::new(),
                release.verified_response(),
            )
            .await
            .unwrap();
        package.recheck().unwrap();
        assert_eq!(*rx.borrow(), release.size());
        println!(
            "{} {} {} {}",
            release.version(),
            release.filename(),
            release.size(),
            release.sha256()
        );
    } else {
        println!("No published stable releases");
    }
}
