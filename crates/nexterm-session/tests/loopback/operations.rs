use super::*;
use nexterm_session::{
    ops::{
        Outcome,
        audit::Journal,
        batch::{Control, Review, Snapshot, State, Target},
    },
    settings::{Settings, Store},
};
use uuid::Uuid;

fn target(session: &Session) -> Target {
    Target {
        profile: Uuid::new_v4(),
        production: false,
        connection: session.operations().unwrap(),
    }
}
fn plan(list: &[Target]) -> Review {
    Review {
        targets: list.to_vec(),
        command: "fixture batch".to_owned().into(),
        parallel: 1,
        seconds: 4,
        stop_on_failure: false,
    }
}
async fn complete(mut batch: Control) -> Snapshot {
    timeout(Duration::from_secs(9), async {
        loop {
            let report = batch.updates.borrow_and_update().clone();
            if report.done {
                return report;
            }
            batch.updates.changed().await.unwrap();
        }
    })
    .await
    .expect("batch never ended")
}
async fn receipt(p: &Peer, count: usize) {
    timeout(Duration::from_secs(5), async {
        while p.count("exec") < count {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap()
}
#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn batch_approval_fail_fast_parallelism_and_private_audit() {
    let p = Peer::start(false);
    let q = Peer::start(false);
    let ((a, mut ea), (b, mut eb)) = tokio::join!(p.connect(), q.connect());
    let mut first = target(&a);
    first.production = true;
    let second = target(&b);
    let hosts = [first, second];
    let rt = Handle::current();
    let path = p.base.path().to_path_buf();
    assert!(plan(&hosts).start(&rt, path.clone(), false).is_err());
    assert_eq!(p.count("exec") + q.count("exec"), 0);
    assert!(!p.path(Journal::FILE).exists());
    fs::write(p.path(Journal::FILE), "broken").unwrap();
    let result = complete(plan(&hosts).start(&rt, path.clone(), true).unwrap()).await;
    assert_eq!(result.count(Outcome::Failure), 2);
    assert_eq!(p.count("exec") + q.count("exec"), 0);
    fs::remove_file(p.path(Journal::FILE)).unwrap();
    fs::write(p.path("batch-behavior"), "error").unwrap();
    let mut fail = plan(&hosts);
    fail.stop_on_failure = true;
    let r = complete(fail.start(&rt, path.clone(), true).unwrap()).await;
    assert_eq!(r.tasks[0].code, Some(19));
    assert_eq!(r.count(Outcome::Failure), 1);
    assert_eq!(r.count(Outcome::Cancelled), 1);
    assert_eq!(q.count("exec"), 0);
    fs::write(p.path("batch-behavior"), "hold").unwrap();
    fs::write(q.path("batch-behavior"), "flood").unwrap();
    let mut both = plan(&hosts);
    both.parallel = 2;
    let mut batch = both.start(&rt, path.clone(), true).unwrap();
    receipt(&p, 2).await;
    receipt(&q, 1).await;
    timeout(Duration::from_secs(4), async {
        while batch.updates.borrow().tasks[1].state != State::Complete(Outcome::Success) {
            batch.updates.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert_eq!(batch.updates.borrow().tasks[0].state, State::Running);
    send(&a, "echo independent");
    wait(
        &mut ea,
        |e| matches!(e,Event::Frame(f) if f.text().contains("reply=independent")),
    )
    .await;
    fs::remove_file(p.path("batch-behavior")).unwrap();
    let r = complete(batch).await;
    assert_eq!(r.count(Outcome::Success), 2);
    assert!(r.tasks[0].output.contains("reply-contents"));
    assert!(r.tasks[1].truncated && r.tasks[1].output.len() < 66_000);
    assert_eq!(Store::<Journal>::load(&path).unwrap().data.records.len(), 4);
    let log = p.read(Journal::FILE);
    for excluded in [
        "fixture batch",
        "reply-contents",
        "error-contents",
        "127.0.0.1",
        "demo",
    ] {
        assert!(!log.contains(excluded));
    }
    a.close();
    b.close();
    closed(&mut ea).await.unwrap();
    closed(&mut eb).await.unwrap();
    assert!(!hosts[0].connection.live() && plan(&hosts).validate().is_err());
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn batch_queued_cancellation_running_stop_timeout_and_loss_are_distinct() {
    let p = Peer::start(false);
    let ((a, mut ea), (b, mut eb)) = tokio::join!(p.connect(), p.connect());
    let hosts = [target(&a), target(&b)];
    let rt = Handle::current();
    let path = p.base.path().to_path_buf();
    let run = |r: Review| r.start(&rt, path.clone(), false).unwrap();
    fs::write(p.path("batch-behavior"), "wait").unwrap();
    let job = run(plan(&hosts));
    receipt(&p, 1).await;
    job.cancel_one(1);
    job.cancel_one(0);
    let r = complete(job).await;
    assert_eq!(p.count("exec"), 1);
    assert_eq!(r.count(Outcome::Cancelled), 1);
    assert_eq!(r.count(Outcome::Unknown), 1);
    let mut slow = plan(&hosts[..1]);
    slow.seconds = 1;
    let r = complete(run(slow)).await;
    assert_eq!(r.count(Outcome::TimedOut), 1);
    fs::write(p.path("batch-behavior"), "unknown").unwrap();
    let r = complete(run(plan(&hosts[..1]))).await;
    assert_eq!(r.count(Outcome::Unknown), 1);
    fs::write(p.path("batch-behavior"), "disconnect").unwrap();
    let r = complete(run(plan(&hosts[..1]))).await;
    assert_eq!(r.count(Outcome::Unknown), 1);
    let _ = closed(&mut ea).await;
    assert!(a.operations().is_none());
    send(&b, "echo independent");
    wait(
        &mut eb,
        |e| matches!(e,Event::Frame(f) if f.text().contains("reply=independent")),
    )
    .await;
    b.close();
    closed(&mut eb).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn imported_profiles_require_individual_trust_before_authentication() {
    let peer = Peer::start(false);
    let path = peer.path("known_hosts");
    let host = format!("[127.0.0.1]:{}", peer.read("port"));
    let original = format!("{host} {}", peer.read("server_key.pub"));
    fs::write(&path, &original).unwrap();
    let login = |profile| {
        let mut c = peer.config();
        c.trust = Trust::Imported(path.clone(), profile);
        start(c)
    };
    let a = Uuid::new_v4();
    let b = Uuid::new_v4();
    for (id, allow, before) in [(a, false, 0), (a, true, 0), (b, false, 1)] {
        let (session, mut events) = login(id);
        let Event::HostKey {
            fingerprint, reply, ..
        } = wait(&mut events, |e| matches!(e, Event::HostKey { .. })).await
        else {
            unreachable!()
        };
        assert_eq!(peer.count("begin_auth"), before);
        assert_eq!(fingerprint, peer.read("fingerprint"));
        reply.send(allow).unwrap();
        if allow {
            wait(&mut events, |e| matches!(e, Event::Ready)).await;
            session.close();
            closed(&mut events).await.unwrap();
        } else {
            closed(&mut events).await.unwrap_err();
            assert_eq!(peer.count("begin_auth"), before);
        }
    }
    let (session, mut events) = login(a);
    wait(&mut events, |e| matches!(e, Event::Ready)).await;
    session.close();
    closed(&mut events).await.unwrap();
    let known = nexterm_session::trust::records(&path).unwrap();
    assert_eq!(known.len(), 1);
    nexterm_session::trust::update_record(&path, &known[0], None).unwrap();
    assert!(peer.read("known_hosts").trim().is_empty());
    let wrong = format!("{host} {}", peer.read("client_key.pub"));
    fs::write(&path, &wrong).unwrap();
    let (_session, mut events) = login(a);
    let error = closed(&mut events).await.unwrap_err();
    assert!(format!("{error:#}").contains("主机密钥已变更"));
    assert_eq!(peer.count("begin_auth"), 2);
    assert_eq!(peer.read("known_hosts"), wrong);
}
