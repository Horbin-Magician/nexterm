//! Metadata only. This schema cannot store commands, output or host names.
use super::Outcome;
use crate::{
    profile::ProfileId,
    settings::{Settings, Store},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Batch,
    Terminate,
}
impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Batch => i18n::t("批量执行"),
            Self::Terminate => i18n::t("请求终止"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub at: i64,
    pub job: Uuid,
    pub task: Uuid,
    pub target: ProfileId,
    pub action: Action,
    pub outcome: Outcome,
}

impl Record {
    pub(super) fn begin(job: Uuid, target: ProfileId, action: Action) -> Self {
        Self {
            at: time::OffsetDateTime::now_utc().unix_timestamp(),
            job,
            task: Uuid::new_v4(),
            target,
            action,
            outcome: Outcome::Unknown,
        }
    }
    pub fn stamp(&self) -> String {
        let Ok(t) = time::OffsetDateTime::from_unix_timestamp(self.at) else {
            return "—".into();
        };
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
            t.year(),
            u8::from(t.month()),
            t.day(),
            t.hour(),
            t.minute(),
            t.second()
        )
    }
    pub fn matches(&self, query: &str) -> bool {
        let value = query.trim().to_lowercase();
        self.action.label().contains(&value)
            || self.target.to_string().contains(&value)
            || self.outcome.label().contains(&value)
            || self.task.to_string().contains(&value)
            || self.job.to_string().contains(&value)
            || self.stamp().to_lowercase().contains(&value)
    }
}
const CAPACITY: usize = 4096;

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Journal {
    pub records: Vec<Record>,
}
impl Settings for Journal {
    const FILE: &'static str = "audit.toml";
    fn validate(&self) -> Result<()> {
        ensure!(self.records.len() <= CAPACITY, i18n::t("审计记录过多"));
        let mut seen = std::collections::HashSet::new();
        for r in &self.records {
            ensure!(
                !r.job.is_nil() && !r.target.is_nil() && !r.task.is_nil() && seen.insert(r.task),
                i18n::t("审计条目标识无效")
            );
        }
        Ok(())
    }
}
/// Write an unknown outcome before submission. On a crash a request is
/// never reported as a success. A deliberate clear is never undone.
pub(super) async fn write(dir: &Path, records: Vec<Record>, start: bool) -> Result<()> {
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || {
        for attempt in 0..6 {
            let store = Store::<Journal>::load(&dir)?;
            let mut next = store.data.clone();
            if start {
                next.records.extend_from_slice(&records);
                let n = next.records.len().saturating_sub(CAPACITY);
                next.records.drain(..n);
            } else {
                for r in &records {
                    if let Some(item) = next.records.iter_mut().find(|i| i.task == r.task) {
                        item.outcome = r.outcome;
                    }
                }
            }
            match store.save(&dir, next) {
                Ok(_) => return Ok(()),
                Err(err) if attempt == 5 => return Err(err),
                Err(_) => std::thread::sleep(Duration::from_millis(25 << attempt)),
            }
        }
        unreachable!()
    })
    .await
    .context(i18n::t("审计任务中断"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn starting_is_fail_closed_and_completion_respects_a_clear() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let mut item = Record::begin(Uuid::new_v4(), Uuid::new_v4(), Action::Batch);
        write(path, vec![item.clone()], true).await.unwrap();
        let saved = Store::<Journal>::load(path).unwrap();
        assert!(saved.data.records[0].matches(&item.task.to_string()[..6]));
        assert!(saved.data.records[0].matches("未知"));
        saved.save(path, Journal::default()).unwrap();
        item.outcome = Outcome::Success;
        write(path, vec![item.clone()], false).await.unwrap();
        assert!(
            Store::<Journal>::load(path)
                .unwrap()
                .data
                .records
                .is_empty()
        );
        std::fs::write(path.join(Journal::FILE), "schema_version=9").unwrap();
        assert!(write(path, vec![item], true).await.is_err());
    }
}
