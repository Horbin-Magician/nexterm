//! Saved snippets are never executed by loading settings. Template values are
//! whole shell words and are quoted at the last step. Never persist parameters.
use crate::{
    profile::{Profile, ProfileId},
    settings::Settings,
    shell::quote,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use zeroize::Zeroizing;

pub const LIMIT: usize = 64 * 1024;
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Library {
    pub snippets: Vec<Snippet>,
    pub startup: BTreeMap<ProfileId, Launch>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snippet {
    pub id: ProfileId,
    pub group: String,
    pub name: String,
    pub favorite: bool,
    pub body: String,
}
impl Snippet {
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.id.is_nil()
                && !self.name.trim().is_empty()
                && [&self.name, &self.group]
                    .iter()
                    .all(|v| v.len() <= 192 && !v.contains(char::is_control)),
            i18n::t("命令片段需要名称，名称及分组最长 192 字节")
        );
        Template::parse(&self.body)?;
        Ok(())
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Launch {
    pub profile: Profile,
    pub cwd: String,
    pub environment: String,
    pub command: String,
}
fn identifier(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 64
        && v.bytes()
            .enumerate()
            .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || (i > 0 && b.is_ascii_digit()))
}
impl Launch {
    pub fn render(&self) -> Result<String> {
        let mut actions = vec![];
        let mut names = HashSet::new();
        if !self.cwd.is_empty() {
            actions.push(crate::shell::change_directory(&self.cwd)?);
        }
        for line in self.environment.lines().filter(|s| !s.trim().is_empty()) {
            let (key, value) = line
                .split_once('=')
                .context(i18n::t("环境变量每行使用 NAME=value 格式"))?;
            ensure!(
                identifier(key) && names.insert(key),
                i18n::t("无效或重复的环境变量名")
            );
            actions.push(format!("export {key}={}", quote(value)?));
        }
        if !self.command.trim().is_empty() {
            let parsed = Template::parse(&self.command)?;
            ensure!(
                parsed.parameters.is_empty(),
                i18n::t("登录动作不能包含未填参数")
            );
            actions.push(self.command.clone());
        }
        ensure!(
            !actions.is_empty(),
            i18n::t("请填写启动目录、环境变量或登录命令")
        );
        let result = actions.join(" && ");
        ensure!(result.len() <= LIMIT, i18n::t("登录动作过长"));
        Ok(result)
    }
}
impl Library {
    pub fn insert(&mut self, snippet: Snippet) -> Result<()> {
        snippet.validate()?;
        if let Some(old) = self.snippets.iter_mut().find(|s| s.id == snippet.id) {
            *old = snippet;
        } else {
            self.snippets.push(snippet);
        }
        self.snippets.sort_by(|a, b| {
            (!a.favorite, &a.group, &a.name).cmp(&(!b.favorite, &b.group, &b.name))
        });
        Ok(())
    }
    pub fn launch(&self, p: &Profile) -> Option<&Launch> {
        self.startup.get(&p.id).filter(|s| s.profile == *p)
    }
}
impl Settings for Library {
    const FILE: &'static str = "commands.toml";
    fn validate(&self) -> Result<()> {
        let mut ids = HashSet::new();
        ensure!(
            self.snippets.len() <= 2048,
            i18n::t("最多保存 2048 条命令片段")
        );
        for s in &self.snippets {
            ensure!(ids.insert(s.id), i18n::t("命令片段标识重复"));
            s.validate()?;
        }
        for (id, start) in &self.startup {
            ensure!(*id == start.profile.id, i18n::t("启动配置目标不匹配"));
            start.profile.validate()?;
            start.render()?;
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub default: Option<String>,
    pub secret: bool,
}
impl Parameter {
    fn parse(s: &str) -> Result<Self> {
        let secret = s.starts_with('!');
        let spec = s.strip_prefix('!').unwrap_or(s);
        let (name, default) = match spec.split_once('=') {
            Some((name, value)) => {
                ensure!(!secret, i18n::t("敏感参数不能保存默认值"));
                ensure!(
                    value.len() <= 4096
                        && !value.contains(['{', '}'])
                        && !value.contains(char::is_control),
                    i18n::t("参数默认值无效")
                );
                (name, Some(value.to_owned()))
            }
            None => (spec, None),
        };
        ensure!(
            identifier(name),
            i18n::t("参数名仅支持字母、下划线和非开头的数字")
        );
        Ok(Self {
            name: name.to_owned(),
            default,
            secret,
        })
    }
}
pub struct Template {
    pub parameters: Vec<Parameter>,
    segments: Vec<(String, usize)>,
    suffix: String,
}
pub struct Expansion {
    pub command: Zeroizing<String>,
    pub preview: String,
    pub sensitive: bool,
}
impl Template {
    pub fn parse(s: &str) -> Result<Self> {
        ensure!(
            !s.trim().is_empty() && s.len() <= LIMIT,
            i18n::t("请输入 1–65536 字节的命令")
        );
        ensure!(
            !s.chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\t')),
            i18n::t("命令含不支持的控制字符")
        );
        let mut quote = None;
        let mut parameters = Vec::<Parameter>::new();
        let mut segments = vec![];
        let mut cursor = 0;
        let mut after = 0;
        let mut escaped = false;
        while cursor < s.len() {
            let rest = &s[cursor..];
            let ch = rest.chars().next().unwrap();
            if escaped {
                escaped = false;
            } else if ch == '\\' && quote != Some('\'') {
                escaped = true;
            } else if rest.starts_with("{{") {
                ensure!(quote.is_none(), i18n::t("参数占位符外不能添加引号"));
                let end = rest.find("}}").context(i18n::t("参数缺少闭合双花括号"))?;
                let end_at = cursor + end + 2;
                ensure!(
                    (cursor == 0 || s[..cursor].ends_with(char::is_whitespace))
                        && (end_at == s.len() || s[end_at..].starts_with(char::is_whitespace)),
                    i18n::t("参数必须独占一个单词，两侧用空格分隔")
                );
                let arg = Parameter::parse(&rest[2..end])?;
                let index = if let Some(i) = parameters.iter().position(|v| v.name == arg.name) {
                    ensure!(parameters[i] == arg, i18n::t("同名参数定义不一致"));
                    i
                } else {
                    ensure!(parameters.len() < 32, i18n::t("每个模板最多 32 个参数"));
                    parameters.push(arg);
                    parameters.len() - 1
                };
                segments.push((s[after..cursor].to_owned(), index));
                after = end_at;
                cursor = end_at;
                continue;
            } else if quote == Some(ch) {
                quote = None;
            } else if quote.is_none() && matches!(ch, '\'' | '"' | '`') {
                quote = Some(ch);
            }
            cursor += ch.len_utf8();
        }
        ensure!(quote.is_none() && !escaped, i18n::t("命令引号或转义未闭合"));
        if !parameters.is_empty() {
            ensure!(
                !s.contains("<<") && !s.contains('`') && !s.contains("$("),
                i18n::t("模板不支持 here 文档或命令替换")
            );
        }
        Ok(Self {
            parameters,
            segments,
            suffix: s[after..].into(),
        })
    }
    pub fn expand(&self, values: &[Zeroizing<String>], posix: bool) -> Result<Expansion> {
        ensure!(
            self.parameters.len() == values.len(),
            i18n::t("参数数量不正确")
        );
        ensure!(
            posix || values.is_empty(),
            i18n::t("参数模板仅支持 Bash 和 zsh")
        );
        let mut command = Zeroizing::new(String::new());
        let mut preview = String::new();
        let mut sensitive = false;
        for (text, index) in &self.segments {
            let p = &self.parameters[*index];
            let value = &values[*index];
            let value = if value.is_empty() {
                p.default
                    .as_deref()
                    .with_context(|| i18n::fmt!("请填写 {}", "Enter {}", p.name))?
            } else {
                value.as_str()
            };
            let word = Zeroizing::new(quote(value)?);
            command.push_str(text);
            command.push_str(&word);
            preview.push_str(text);
            preview.push_str(if p.secret {
                "'••••••'"
            } else {
                &word
            });
            sensitive |= p.secret;
            ensure!(command.len() <= LIMIT, i18n::t("替换后命令过长"));
        }
        command.push_str(&self.suffix);
        preview.push_str(&self.suffix);
        ensure!(command.len() <= LIMIT, i18n::t("替换后命令过长"));
        Ok(Expansion {
            command,
            preview,
            sensitive,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn template_requires_verified_words_and_never_displays_secrets() {
        let t = Template::parse("printf '%s' {{dir=/tmp}} {{!key}} {{dir=/tmp}}").unwrap();
        assert_eq!(t.parameters.len(), 2);
        let values = [
            Zeroizing::new(String::new()),
            Zeroizing::new("a'; echo test".to_owned()),
        ];
        let out = t.expand(&values, true).unwrap();
        assert!(out.sensitive && !out.preview.contains("echo"));
        assert_eq!(
            out.command.as_str(),
            r#"printf '%s' '/tmp' 'a'\''; echo test' '/tmp'"#
        );
        assert!(t.expand(&values, false).is_err());
        assert!(
            t.expand(&[Zeroizing::default(), Zeroizing::default()], true)
                .is_err()
        );
        for bad in [
            "ls '{{a}}'",
            "echo {{x}};",
            "echo {{x}} {{!x}}",
            "echo {{a",
            "echo {{!x=secret}}",
            "echo 'x",
            "echo {{}}",
            "x\\",
            "cat <<EOF\n{{f}}\nEOF",
        ] {
            assert!(Template::parse(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn startup_uses_exact_saved_profile_and_quotes_environment() {
        let profile = Profile {
            id: ProfileId::new_v4(),
            name: "test".into(),
            user: "demo".into(),
            host: "localhost".into(),
            port: 22,
            auth: crate::profile::Method::Password,
            key_path: None,
            group: String::new(),
        };
        let mut launch = Launch {
            profile: profile.clone(),
            cwd: "/tmp/a ' b".into(),
            environment: "APP=hello world".into(),
            command: "pwd".into(),
        };
        assert_eq!(
            launch.render().unwrap(),
            r#"builtin cd -- '/tmp/a '\'' b' && export APP='hello world' && pwd"#
        );
        launch.environment.push_str("\nAPP=dup");
        assert!(launch.render().is_err());
        let mut lib = Library::default();
        lib.startup.insert(profile.id, launch);
        let mut changed = profile;
        changed.user = "other".into();
        assert!(lib.launch(&changed).is_none());
    }
}
