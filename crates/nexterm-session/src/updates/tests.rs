use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Write as _};
use tempfile::{NamedTempFile, tempdir};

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

#[tokio::test]
#[ignore = "opt-in HTTPS check of the official latest release"]
async fn official_latest() {
    if let Some(release) = check().await.unwrap() {
        let client = client().unwrap();
        let sums = bounded(asset_response(&client, &release.sums).await.unwrap(), 65536)
            .await
            .unwrap();
        let data = bounded(
            asset_response(&client, &release.manifest).await.unwrap(),
            65536,
        )
        .await
        .unwrap();
        release.validate(&sums, &data).unwrap();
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
