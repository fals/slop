//! Configuration: defaults < ~/.config/slop/config.toml < <project>/.slop/config.toml
//! < env (SLOP_PROVIDER, SLOP_MODEL, SLOP_BASE_URL) < CLI flags (applied by main).
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    Anthropic,
    #[serde(rename = "openai")]
    OpenAi,
    ClaudeCli,
}

impl std::str::FromStr for Provider {
    type Err = anyhow::Error;
    fn from_str(s: &str) -> Result<Self> {
        Ok(match s {
            "anthropic" => Provider::Anthropic,
            "openai" => Provider::OpenAi,
            "claude-cli" => Provider::ClaudeCli,
            _ => bail!("unknown provider `{s}` (anthropic, openai, claude-cli)"),
        })
    }
}

#[derive(Debug, Clone)]
pub struct ModelConfig {
    pub provider: Provider,
    pub model: String,
    /// None = provider default (anthropic honours ANTHROPIC_BASE_URL).
    pub base_url: Option<String>,
    /// Env var holding the key. None = provider default
    /// (ANTHROPIC_API_KEY / ANTHROPIC_AUTH_TOKEN, OPENAI_API_KEY).
    pub api_key_env: Option<String>,
    pub max_tokens: u32,
    /// Path of the official Claude Code binary for the claude-cli provider.
    pub claude_bin: String,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub model: ModelConfig,
    /// Max model calls per user turn.
    pub max_steps: usize,
    pub command_timeout_secs: u64,
    /// Max chars of command output fed back to the model (head+tail kept).
    pub output_limit: usize,
    /// Transcript size (chars) that triggers auto-compaction.
    pub compact_at_chars: usize,
    pub cwd: PathBuf,
    /// Nearest ancestor of cwd containing .git, else cwd.
    pub project_dir: PathBuf,
    /// `--bare`: no hooks, skills or instruction files (AGENTS.md, CLAUDE.md).
    pub bare: bool,
    /// One task (`-p` or stdin), then exit: no later turn can receive a message.
    pub headless: bool,
}

#[derive(Debug, Default, Deserialize)]
struct FileConfig {
    provider: Option<Provider>,
    model: Option<String>,
    base_url: Option<String>,
    api_key_env: Option<String>,
    max_tokens: Option<u32>,
    claude_bin: Option<String>,
    max_steps: Option<usize>,
    command_timeout_secs: Option<u64>,
    output_limit: Option<usize>,
    compact_at_chars: Option<usize>,
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

pub fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"))
}

pub fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share"))
}

pub fn find_project_dir(cwd: &Path) -> PathBuf {
    cwd.ancestors().find(|d| d.join(".git").exists()).unwrap_or(cwd).to_path_buf()
}

fn read_file(path: &Path) -> Result<FileConfig> {
    match std::fs::read_to_string(path) {
        Ok(s) => toml::from_str(&s).with_context(|| format!("parsing {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(FileConfig::default()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

fn default_provider() -> Provider {
    let has = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    if has("ANTHROPIC_API_KEY") || has("ANTHROPIC_AUTH_TOKEN") || has("ANTHROPIC_BASE_URL") {
        Provider::Anthropic
    } else if has("OPENAI_API_KEY") {
        Provider::OpenAi
    } else {
        Provider::ClaudeCli
    }
}

impl Config {
    /// `--provider`: switching to another provider also switches to its default
    /// model (a model name belongs to one provider), unless SLOP_MODEL names one.
    /// The same provider keeps the configured model.
    pub fn set_provider(&mut self, p: Provider) {
        if p != self.model.provider && std::env::var_os("SLOP_MODEL").is_none_or(|v| v.is_empty()) {
            self.model.model = default_model(p).into();
        }
        self.model.provider = p;
    }
}

pub fn default_model(p: Provider) -> &'static str {
    match p {
        Provider::Anthropic => "claude-opus-5-5",
        Provider::OpenAi => "gpt-5",
        Provider::ClaudeCli => "opus",
    }
}

impl Config {
    pub fn load(cwd: PathBuf) -> Result<Config> {
        let project_dir = find_project_dir(&cwd);
        let layers =
            [read_file(&config_home().join("slop/config.toml"))?, read_file(&project_dir.join(".slop/config.toml"))?];
        let mut f = FileConfig::default();
        for l in layers {
            macro_rules! take { ($($k:ident),*) => { $( if l.$k.is_some() { f.$k = l.$k; } )* } }
            take!(
                provider,
                model,
                base_url,
                api_key_env,
                max_tokens,
                claude_bin,
                max_steps,
                command_timeout_secs,
                output_limit,
                compact_at_chars
            );
        }
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        let provider = match env("SLOP_PROVIDER") {
            Some(p) => p.parse()?,
            None => f.provider.unwrap_or_else(default_provider),
        };
        let model = env("SLOP_MODEL").or(f.model).unwrap_or_else(|| default_model(provider).into());
        Ok(Config {
            model: ModelConfig {
                provider,
                model,
                base_url: env("SLOP_BASE_URL").or(f.base_url),
                api_key_env: f.api_key_env,
                max_tokens: f.max_tokens.unwrap_or(16_000),
                claude_bin: f.claude_bin.unwrap_or_else(|| "claude".into()),
            },
            max_steps: f.max_steps.unwrap_or(100),
            command_timeout_secs: f.command_timeout_secs.unwrap_or(120),
            output_limit: f.output_limit.unwrap_or(20_000),
            compact_at_chars: f.compact_at_chars.unwrap_or(400_000),
            cwd,
            project_dir,
            bare: false,
            headless: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(provider: Provider, model: &str) -> Config {
        let mut c = Config::load(std::env::temp_dir()).unwrap();
        c.model.provider = provider;
        c.model.model = model.into();
        c
    }

    #[test]
    fn provider_flag_keeps_the_model_of_the_same_provider() {
        let mut c = cfg(Provider::ClaudeCli, "sonnet");
        c.set_provider(Provider::ClaudeCli);
        assert_eq!(c.model.model, "sonnet");
    }

    #[test]
    fn provider_flag_switches_to_the_new_providers_default_model() {
        let mut c = cfg(Provider::ClaudeCli, "sonnet");
        c.set_provider(Provider::OpenAi);
        assert_eq!((c.model.provider, c.model.model.as_str()), (Provider::OpenAi, "gpt-5"));
    }
}
