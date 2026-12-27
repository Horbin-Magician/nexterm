//! The preview is an immutable execution plan. Only descendants of a
//! successfully prepared directory can be written. A retry starts with a scan.
use super::*;
use crate::{Collision, Event, FailureKind, FileTicket, Operation, transfer};
use std::collections::{HashSet, VecDeque};

#[derive(Clone, Debug)]
pub struct Plan {
    peer: Peer,
    root: Location,
    size: u64,
    steps: Vec<Step>,
}
#[derive(Clone, Debug)]
pub struct Step {
    pub source: Item,
    pub target: Location,
    pub operation: Transfer,
    parent: Option<usize>,
}
#[derive(Clone, Debug)]
pub enum Transfer {
    File,
    Create,
    Merge,
    Skip(String),
    Error(String),
}
impl Transfer {
    pub fn label(&self) -> &str {
        match self {
            Self::File => i18n::t("传输"),
            Self::Create => i18n::t("新建目录"),
            Self::Merge => i18n::t("合并目录"),
            Self::Skip(reason) | Self::Error(reason) => reason,
        }
    }
}
impl Plan {
    pub fn destination(&self) -> &Location {
        &self.root
    }
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }
    pub fn size(&self) -> u64 {
        self.size
    }
}

impl Work<'_> {
    pub(super) async fn scan(&self, selection: Vec<Item>, destination: Location) -> Result<Plan> {
        ensure!(
            !selection.is_empty() && selection.len() <= MAX_NODES,
            i18n::t("请选择 1–16384 项")
        );
        ensure!(
            selection
                .iter()
                .all(|item| item.path.remote() != destination.remote()),
            i18n::t("仅支持本地和远程间传输")
        );
        ensure!(
            self.directory(destination.clone()).await? == destination,
            i18n::t("目标目录已重定向，请刷新")
        );
        let mut queue: VecDeque<_> = selection
            .into_iter()
            .map(|item| (item, destination.clone(), None, 0, true))
            .collect();
        let mut seen = HashSet::new();
        let mut steps = Vec::new();
        let mut size = 0u64;
        while let Some((mut source, dir, parent, depth, existing)) = queue.pop_front() {
            self.check()?;
            let id = steps.len();
            ensure!(id < MAX_NODES, i18n::t("每批最多扫描 16384 项，请缩小范围"));
            let mut target = dir.clone();
            let operation = async {
                if source.kind == EntryKind::Other {
                    return Ok(Transfer::Skip(i18n::t("跳过链接或特殊项").into()));
                }
                target = dir.child(source.path.name())?;
                if !seen.insert(target.clone()) {
                    return Ok(Transfer::Skip(i18n::t("批次内同名，跳过").into()));
                }
                let present = if existing {
                    self.stat(&target).await?
                } else {
                    None
                };
                if let Some(item) = &present
                    && (item.kind != EntryKind::Folder || source.kind != EntryKind::Folder)
                {
                    return Ok(Transfer::Skip(i18n::t("已有同名项，跳过").into()));
                }
                if source.kind == EntryKind::File {
                    size = size
                        .checked_add(source.size.unwrap_or(0))
                        .context(i18n::t("合计大小溢出"))?;
                    return Ok(Transfer::File);
                }
                ensure!(depth < MAX_DEPTH, i18n::t("目录超过 48 层"));
                // A Windows SFTP server can return an older directory mtime
                // in READDIR than in LSTAT. Capture the direct observation
                // before enumerating children for this read-only preview.
                // Execution still verifies the entire immutable snapshot.
                let current = self.inspect(&source).await?;
                if source.path.remote() && source.mtime.is_some() && current.mtime.is_some() {
                    source.mtime = current.mtime;
                }
                ensure!(source == current, i18n::t("文件属性已变化，请刷新后重试"));
                let children = self.list(source.path.clone()).await?;
                ensure!(
                    children.directory == source.path,
                    i18n::t("源目录重定向，已停止")
                );
                ensure!(
                    children.skipped == 0,
                    i18n::fmt!(
                        "目录中有 {} 个无法读取的名称，未复制此目录",
                        "{} unreadable names. Directory skipped.",
                        children.skipped
                    )
                );
                ensure!(
                    queue.len() + id + 1 + children.items.len() <= MAX_NODES,
                    i18n::t("超过批次最大项数，未复制此目录")
                );
                let merge = present.is_some();
                for child in children.items {
                    queue.push_back((child, target.clone(), Some(id), depth + 1, merge));
                }
                Ok::<_, anyhow::Error>(if merge {
                    Transfer::Merge
                } else {
                    Transfer::Create
                })
            }
            .await
            .unwrap_or_else(|err| Transfer::Error(format!("{err:#}")));
            if id % 32 == 0 {
                self.progress.send_modify(|p| {
                    p.items = id + 1;
                    p.current = source.path.display();
                });
                tokio::task::yield_now().await;
            }
            steps.push(Step {
                source,
                target,
                operation,
                parent,
            });
        }
        self.check()?;
        Ok(Plan {
            peer: self.peer.clone(),
            root: destination,
            size,
            steps,
        })
    }

    async fn stream(&self, mut operation: Operation, done: u64) -> Result<(u64, String)> {
        let ticket = FileTicket::new(self.stop.child_token());
        let (events, mut rx) = mpsc::channel(8);
        let mut cleanup = None;
        let result = {
            let mut runner = transfer::Progress {
                events: &events,
                ticket: &ticket,
                cleanup: &mut cleanup,
            };
            let run = runner.run(self.sftp, &mut operation, Collision::Ask);
            tokio::pin!(run);
            loop {
                tokio::select! {
                    result=&mut run=>break result,
                    Some(event)=rx.recv()=>match event{
                        Event::Progress{bytes,..}=>self.progress.send_modify(|p|p.bytes=done.saturating_add(bytes)),
                        Event::Finalizing{..}=>self.progress.send_modify(|p|p.committing=true),
                        _=>{}
                    },
                }
            }
        };
        ticket.finish();
        let note = cleanup
            .map(|p| i18n::fmt!("请核对临时文件 {p}", "Check temporary file {p}"))
            .unwrap_or_default();
        match result {
            Ok(bytes) => Ok((bytes, note)),
            Err(e) if !note.is_empty() => Err(e.context(note)),
            Err(e) => Err(e),
        }
    }
    async fn execute(&self, step: &Step, done: u64) -> Result<(u64, String)> {
        self.verify(&step.source).await?;
        self.check_parent(&step.target).await?;
        self.check()?;
        match step.operation {
            Transfer::Create => self.create(&step.target, true).await?,
            Transfer::Merge => {
                ensure!(
                    self.stat(&step.target)
                        .await?
                        .is_some_and(|m| m.kind == EntryKind::Folder)
                        && self.directory(step.target.clone()).await? == step.target,
                    i18n::t("合并目录已变化，请重新预览")
                );
            }
            Transfer::File => {
                let operation = match (&step.source.path, &step.target) {
                    (Location::Remote(remote), Location::Local(local)) => Operation::Download {
                        remote: remote.clone(),
                        local: local.clone(),
                    },
                    (Location::Local(local), Location::Remote(remote)) => Operation::Upload {
                        remote: remote.clone(),
                        local: local.clone(),
                    },
                    _ => bail!(i18n::t("传输方向错误")),
                };
                return self.stream(operation, done).await;
            }
            Transfer::Skip(_) | Transfer::Error(_) => unreachable!(),
        }
        Ok((0, step.operation.label().to_owned()))
    }
    pub(super) async fn copy(&self, plan: Plan) -> Result<Report> {
        ensure!(
            plan.peer == self.peer,
            i18n::t("连接身份已变化，请重新预览")
        );
        let mut records: Vec<Record> = Vec::with_capacity(plan.steps.len());
        let mut done = 0u64;
        self.progress.send_modify(|p| {
            p.total = plan.steps.len();
            p.size = plan.size;
        });
        for step in plan.steps {
            self.progress.send_modify(|p| {
                p.items = records.len();
                p.bytes = done;
                p.current = step.source.path.display();
                p.committing = false;
            });
            let mut bytes = 0;
            let (status, message) = if self.stop.is_cancelled() {
                (Outcome::Cancelled, String::new())
            } else if step
                .parent
                .is_some_and(|i| records[i].status != Outcome::Success)
            {
                (Outcome::Skipped, i18n::t("父目录未成功，已跳过").into())
            } else {
                match &step.operation {
                    Transfer::Skip(note) => (Outcome::Skipped, note.clone()),
                    Transfer::Error(note) => (Outcome::Failed, note.clone()),
                    _ => match self.execute(&step, done).await {
                        Ok((count, note)) => {
                            bytes = count;
                            done = done.saturating_add(count);
                            (Outcome::Success, note)
                        }
                        Err(err) => {
                            let status = match err.downcast_ref::<FailureKind>() {
                                Some(FailureKind::Unconfirmed) => Outcome::Unconfirmed,
                                Some(FailureKind::Cancelled) => Outcome::Cancelled,
                                Some(FailureKind::Conflict) => Outcome::Skipped,
                                _ => Outcome::Failed,
                            };
                            (status, format!("{err:#}"))
                        }
                    },
                }
            };
            records.push(Record {
                path: step.target,
                status,
                message,
                bytes,
            });
        }
        self.progress.send_modify(|p| {
            p.items = records.len();
            p.bytes = done;
            p.committing = false;
        });
        Ok(Report { records })
    }
}
