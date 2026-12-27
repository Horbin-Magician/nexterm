//! Interactive responses belong to this connection and this one prompt
//! round. They are never included in diagnostics or serialized settings.
use super::{Event, ssh::Client};
use anyhow::{Context, Result, bail, ensure};
use russh::{
    client::KeyboardInteractiveAuthResponse as Reply,
    keys::{
        self,
        agent::{
            AgentIdentity,
            client::{AgentClient, AgentStream},
        },
    },
};
use std::time::Duration;
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};
use zeroize::Zeroizing;

pub type Agent = AgentClient<Box<dyn AgentStream + Send + Unpin>>;

pub struct Prompt {
    pub text: String,
    pub echo: bool,
}
pub struct Challenge {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub name: String,
    pub instructions: String,
    pub prompts: Vec<Prompt>,
    pub reply: oneshot::Sender<Vec<Zeroizing<String>>>,
}

fn label(text: &str) -> String {
    text.chars()
        .take(512)
        .map(|c| {
            if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

pub(super) async fn interactive(
    client: &mut Client,
    events: &mpsc::Sender<Event>,
    user: &str,
    host: &str,
    port: u16,
    limit: Duration,
) -> Result<()> {
    let mut result = timeout(
        limit,
        client.authenticate_keyboard_interactive_start(user, None),
    )
    .await
    .context(i18n::t("交互认证超时"))??;
    for _ in 0..16 {
        match result {
            Reply::Success => return Ok(()),
            Reply::Failure { .. } => bail!(i18n::t("交互认证失败，请检查认证方式或验证码")),
            Reply::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                ensure!(prompts.len() <= 16, i18n::t("认证问题过多，已停止"));
                let count = prompts.len();
                let answers = if count == 0 && name.is_empty() && instructions.is_empty() {
                    Vec::new()
                } else {
                    let (reply, rx) = oneshot::channel();
                    events
                        .send(Event::Challenge(Challenge {
                            host: host.to_string(),
                            port,
                            user: user.to_string(),
                            name: label(&name),
                            instructions: label(&instructions),
                            prompts: prompts
                                .into_iter()
                                .map(|p| Prompt {
                                    text: label(&p.prompt),
                                    echo: p.echo,
                                })
                                .collect(),
                            reply,
                        }))
                        .await
                        .map_err(|_| anyhow::anyhow!(i18n::t("窗口已关闭")))?;
                    let answers = timeout(Duration::from_secs(120), rx)
                        .await
                        .context(i18n::t("等待认证输入超时"))?
                        .context(i18n::t("用户已取消认证"))?;
                    ensure!(answers.len() == count, i18n::t("认证回答数量不符"));
                    answers.into_iter().map(|v| v.as_str().to_owned()).collect()
                };
                result = timeout(
                    limit,
                    client.authenticate_keyboard_interactive_respond(answers),
                )
                .await
                .context(i18n::t("交互认证超时"))??;
            }
        }
    }
    bail!(i18n::t("交互认证轮次过多，已停止"))
}

async fn system_agent() -> Result<Agent> {
    #[cfg(unix)]
    let client = AgentClient::connect_env().await;
    #[cfg(windows)]
    let client = AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent").await;
    client.map(|c| c.dynamic()).map_err(|_| {
        anyhow::anyhow!(i18n::t(
            "无法连接本机 SSH Agent，请启动服务并添加身份，或切换认证方式"
        ))
    })
}

pub(super) async fn agent(client: &mut Client, user: &str, existing: Option<Agent>) -> Result<()> {
    let mut agent = match existing {
        Some(agent) => agent,
        None => system_agent().await?,
    };
    if let Some(binding) = client.agent_session_binding() {
        // Older agents can reject the optional OpenSSH extension. The agent
        // still enforces the constraints of each key on a signing request.
        match agent.bind_session(binding, false).await {
            Ok(()) | Err(keys::Error::AgentFailure) => {}
            Err(_) => bail!(i18n::t("SSH Agent 会话绑定失败")),
        }
    }
    let identities = agent
        .request_identities()
        .await
        .context(i18n::t("无法读取 SSH Agent 身份"))?;
    let mut offered = 0;
    for identity in identities {
        let AgentIdentity::PublicKey { key, .. } = identity else {
            continue;
        };
        if offered >= 5 {
            break;
        }
        offered += 1;
        let hash = if key.algorithm().is_rsa() {
            Some(
                client
                    .best_supported_rsa_hash()
                    .await?
                    .flatten()
                    .unwrap_or(keys::HashAlg::Sha256),
            )
        } else {
            None
        };
        let result = client
            .authenticate_publickey_with(user, key, hash, &mut agent)
            .await
            .map_err(|_| anyhow::anyhow!(i18n::t("SSH Agent 已拒绝签名或连接中断")))?;
        if result.success() {
            return Ok(());
        }
        if matches!(
            result,
            russh::client::AuthResult::Failure {
                partial_success: true,
                ..
            }
        ) {
            bail!(i18n::t(
                "服务器还要求其他认证步骤，请改用交互认证或联系管理员"
            ))
        }
    }
    ensure!(offered > 0, i18n::t("本机 SSH Agent 没有可用的公钥身份"));
    bail!(i18n::t("服务器未接受所提供的 SSH Agent 身份"))
}
