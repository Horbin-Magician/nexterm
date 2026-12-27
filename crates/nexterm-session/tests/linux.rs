//! Real Linux /proc and independent SSH channels against tests/linux_guest.py.
#[path = "linux/interactive.rs"]
mod interactive;
use anyhow::{Context, Result, ensure};
use nexterm_session::{
    Auth, CancellationToken, Connection, Event, Input, Session, Size, Trust,
    ops::{
        Outcome,
        metrics::{Monitor, Sample, Sort},
    },
};
use std::{fs, path::PathBuf, sync::Arc, time::Duration};
use tokio::{runtime::Handle, time::timeout};
use uuid::Uuid;

async fn sample(w: &mut Monitor) -> Result<Arc<Sample>> {
    timeout(Duration::from_secs(17), w.updates.changed()).await??;
    let r = w.updates.borrow_and_update();
    ensure!(r.error.is_none(), "sampling failed: {:?}", r.error);
    r.sample.clone().context("no sample")
}

#[tokio::test]
#[ignore = "run python tests/m10.py"]
async fn linux_snapshot_and_identity_bound_signal() -> Result<()> {
    let dir = PathBuf::from(std::env::var_os("NEXTERM_LINUX_ROOT").context("use tests/m10.py")?);
    let connection = Connection {
        user: "demo".into(),
        host: "127.0.0.1".into(),
        port: fs::read_to_string(dir.join("port"))?.parse()?,
        auth: Auth::Key {
            path: dir.join("client_key"),
            passphrase: None,
        },
        trust: Trust::Pinned(fs::read_to_string(dir.join("fingerprint"))?),
    };
    let rt = Handle::current();
    let (session, mut events) = Session::start(&rt, connection, Size::new(96, 30))?;
    timeout(Duration::from_secs(20), async {
        while let Some(e) = events.next().await {
            match e {
                Event::Frame(f) if f.text().contains("demo@") => return Ok(()),
                Event::Closed(Err(e)) => return Err(e),
                _ => (),
            }
        }
        anyhow::bail!("no shell")
    })
    .await??;
    if std::env::var_os("NEXTERM_SHELLS").is_some() {
        interactive::exercise(&session, &mut events).await?;
    }
    let remote = session.operations().context("no channel handle")?;
    let mut simple = remote.monitor(&rt, 1, false)?;
    let first = sample(&mut simple).await?;
    assert!(first.processes().is_empty());
    assert!(
        first.memory.is_some()
            && first.kernel.is_some()
            && first.uptime.is_some()
            && first.load.is_some()
            && first.swap.is_some()
    );
    let second = sample(&mut simple).await?;
    println!(
        "Linux {:?} {:?} CPU={:?}% RAM={:?} swap={:?} root={:?} rx/tx={:?} load={:?} uptime={:?} channel={:?}",
        second.os,
        second.kernel,
        second.cpu,
        second.memory,
        second.swap,
        second.root,
        second.network,
        second.load,
        second.uptime,
        second.latency
    );
    assert!(second.cpu.is_some() && second.network.is_some());
    println!("Temporary volume {:?}", second.temporary);
    assert_eq!(second.temporary.unwrap().total, 32 * 1024 * 1024);
    let mut stopped = simple.updates.clone();
    drop(simple);
    timeout(Duration::from_secs(4), stopped.changed())
        .await?
        .unwrap_err();
    session.send(Input::Text(
        "sleep 210 & echo NX_CHILD=$!; wait $!; echo NX_REAPED\r".into(),
    ))?;
    let pid = timeout(Duration::from_secs(8), async {
        while let Some(e) = events.next().await {
            if let Event::Frame(f) = e
                && let Some(pid) = f
                    .text()
                    .lines()
                    .filter_map(|l| l.trim().strip_prefix("NX_CHILD=")?.parse::<u32>().ok())
                    .next()
            {
                return Some(pid);
            }
        }
        None
    })
    .await?
    .context("missing disposable child")?;
    let mut full = remote.monitor(&rt, 2, true)?;
    let _ = sample(&mut full).await?;
    let s = sample(&mut full).await?;
    let child = s
        .matching("sleep", Sort::Pid, false)
        .into_iter()
        .find(|p| p.pid() == pid)
        .context("child not found")?;
    println!(
        "Processes={} child={} {:?} CPU={:?} RSS={:?}",
        s.processes().len(),
        child.pid(),
        child.name(),
        child.cpu(),
        child.memory()
    );
    assert!(child.cpu().is_some() && child.memory().is_some());
    assert!(full.select(1).is_err());
    let first = full.select(pid)?;
    let again = full.select(pid)?;
    let target = Uuid::new_v4();
    let stop = CancellationToken::new();
    let r = first.confirm(&dir, target, &stop).await?;
    println!("Request: {}", r.note);
    assert!(!r.audit_failed);
    if std::env::var_os("NEXTERM_MINIMAL").is_some() {
        assert_eq!(r.outcome, Outcome::Failure);
        assert!(r.note.contains("pidfd"));
        assert!(
            sample(&mut full)
                .await?
                .processes()
                .iter()
                .any(|p| p.pid() == pid)
        );
    } else {
        assert_eq!(r.outcome, Outcome::Success);
        timeout(Duration::from_secs(8), async {
            while let Some(e) = events.next().await {
                if let Event::Frame(f) = e
                    && f.text().lines().any(|l| l.trim() == "NX_REAPED")
                {
                    return Ok(());
                }
            }
            anyhow::bail!("shell did not reap child")
        })
        .await??;
        let mut remaining = 3;
        while sample(&mut full)
            .await?
            .processes()
            .iter()
            .any(|p| p.pid() == pid)
        {
            remaining -= 1;
            ensure!(remaining > 0, "child survived the signal");
        }
        let r = again.confirm(&dir, target, &stop).await?;
        println!("Repeat: {}", r.note);
        assert_eq!(r.outcome, Outcome::Failure);
        assert!(r.note.contains("已退出") || r.note.contains("身份"));
    }
    drop(full);
    session.close();
    timeout(Duration::from_secs(8), async {
        while let Some(e) = events.next().await {
            if let Event::Closed(result) = e {
                return result;
            }
        }
        anyhow::bail!("missing close")
    })
    .await??;
    assert!(!remote.live());
    Ok(())
}
