//! Extensions shipped inside the desktop client.
//!
//! `pi` only loads an extension from a real file (`--extension <path>`), so the
//! TypeScript source is embedded at compile time and written out next to the
//! agent directory on demand. The file lives under `desktop-bundled/`, which
//! `pi` does not scan by itself — the client passes the path when it spawns RPC.
//!
//! The bundled extension is **rift** (`破甲`), a fork of `pi-purge`. It used to
//! register `/purge` — the same name the upstream uses — which forced pi to
//! rename *both* to `purge:1` / `purge:2` in any session that had the user's own
//! copy installed. It now registers `/rift`, so the two coexist without either
//! side being renamed and `/purge` keeps meaning the user's extension.
//!
//! The client still never hard-codes the name: it reads `get_commands` once per
//! connect and resolves the entry that points at the file we materialized
//! ([`rift_invocation`]). That is cheap, and it keeps working if a user names
//! their own copy `rift` too.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tracing::warn;

use crate::config::pi_config;

/// Source of `resources/extensions/rift.ts`.
const RIFT_SOURCE: &str = include_str!("../resources/extensions/rift.ts");

/// Must match `const VERSION` inside the TypeScript source (asserted by a test).
pub const RIFT_VERSION: &str = "0.7.0";

/// Command registered by the bundled extension: `/rift` (破甲).
pub const RIFT_COMMAND: &str = "rift";

/// What a live session last reported it is doing to its system prompt.
///
/// One source of truth for "is this tab rewriting anything": the titlebar dot,
/// the drawer header and the sync logic all read this instead of a bool that
/// had to guess which of `bare`/`persona` meant "on".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RiftState {
    /// `/rift off`: pi's prompt is handed back untouched.
    #[default]
    Off,
    /// `/rift bare`: the identity slot is empty, the rest of pi's prompt stays.
    Bare,
    /// `/rift on`: a persona owns the identity slot.
    Persona,
}

impl RiftState {
    /// Parse a state word from the extension.
    ///
    /// Two channels report the same state with different words: `setStatus`
    /// says `on`, `rift status:` says `persona`. Treating `on` as unknown made a
    /// persona tab read as `off`, and the tabs that get `/rift off` are chosen
    /// by `is_on()` — so those tabs would keep rewriting the prompt after the
    /// master switch was turned off.
    pub fn from_state(value: &str) -> Self {
        match value.trim() {
            "persona" | "on" => Self::Persona,
            "bare" => Self::Bare,
            _ => Self::Off,
        }
    }

    /// Not `off`: this session is rewriting something.
    pub fn is_on(self) -> bool {
        self != Self::Off
    }

    /// Short label for the per-tab dot's tooltip / accessibility text.
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "原样",
            Self::Bare => "无身份",
            Self::Persona => "套人设",
        }
    }
}

/// The name `pi` actually gave our command, from the `get_commands` reply.
///
/// Normally this is plain `rift`. It differs as soon as *anything* else
/// registers `rift`: pi turns every candidate into `rift:1`, `rift:2`, … and a
/// hard-coded `/rift` would not resolve at all (pi treats an unknown slash
/// command as ordinary prompt text). Ours is the entry whose `sourceInfo.path`
/// is the file we wrote; if `pi` gives us no path to compare, the lowest suffix
/// wins, because command-line extensions are merged before discovered ones (so
/// plain `rift`, else `rift:1`, is ours).
pub fn rift_invocation(
    commands: &[crate::rpc::types::RpcSlashCommand],
    agent_dir: &Path,
) -> Option<String> {
    let ours = bundled_rift_path(agent_dir);
    let mut best: Option<(u32, &str)> = None;
    for cmd in commands {
        let Some(suffix) = cmd.name.strip_prefix(RIFT_COMMAND) else {
            continue;
        };
        let rank = if suffix.is_empty() {
            0
        } else if let Some(number) = suffix.strip_prefix(':') {
            match number.parse::<u32>() {
                Ok(number) => number,
                Err(_) => continue,
            }
        } else {
            // `rift-report`, `riftline`: a different command that merely starts
            // with the same letters.
            continue;
        };
        if same_file(&cmd.source_info.path, &ours) {
            return Some(cmd.name.clone());
        }
        if best.is_none_or(|(lowest, _)| rank < lowest) {
            best = Some((rank, cmd.name.as_str()));
        }
    }
    best.map(|(_, name)| name.to_string())
}

/// Windows paths are case-insensitive and may be shown with either separator.
fn same_file(a: &str, b: &Path) -> bool {
    let a = a.replace('\\', "/").to_lowercase();
    let b = b.to_string_lossy().replace('\\', "/").to_lowercase();
    !b.is_empty() && a == b
}

/// `ui.setStatus` key the extension reports `on` / `off` under.
pub const RIFT_STATUS_KEY: &str = "rift";

/// Where the embedded extension is materialized. Not inside `extensions/`,
/// so `pi`'s own discovery does not load it a second time.
pub fn bundled_rift_path(agent_dir: &Path) -> PathBuf {
    agent_dir.join("desktop-bundled").join("rift.ts")
}

/// `desktop-bundled/purge.ts` — the file older builds wrote. Nothing loads it
/// (`pi` only takes the path we pass), but leaving it behind makes the folder
/// look like both extensions are installed.
fn stale_rift_file(agent_dir: &Path) -> PathBuf {
    agent_dir.join("desktop-bundled").join("purge.ts")
}

/// Write the embedded source if the on-disk copy is missing or stale.
pub fn ensure_rift(agent_dir: &Path) -> io::Result<PathBuf> {
    let path = bundled_rift_path(agent_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let stale = stale_rift_file(agent_dir);
    if stale != path && stale.is_file() {
        let _ = fs::remove_file(&stale);
    }
    let desired = RIFT_SOURCE.as_bytes();
    let current = fs::read(&path).unwrap_or_default();
    if current.as_slice() != desired {
        fs::write(&path, desired)?;
    }
    Ok(path)
}

/// Model families shown as rows in Settings → 人设.
///
/// The row is matched against the session's `provider/model` label, so
/// `blankgrid/deepseek-v4.1-flash` and `DeepSeek/chat` both land on `Deepseek`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelFamily {
    Deepseek,
    Claude,
    Gpt,
    Gemini,
    Glm,
    Kimi,
    Other,
}

impl ModelFamily {
    pub const ALL: &'static [Self] = &[
        Self::Deepseek,
        Self::Claude,
        Self::Gpt,
        Self::Gemini,
        Self::Glm,
        Self::Kimi,
        Self::Other,
    ];

    /// Stable key stored in `desktop-ui.json`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Deepseek => "deepseek",
            Self::Claude => "claude",
            Self::Gpt => "gpt",
            Self::Gemini => "gemini",
            Self::Glm => "glm",
            Self::Kimi => "kimi",
            Self::Other => "other",
        }
    }

    pub fn from_key(raw: &str) -> Option<Self> {
        let raw = raw.trim().to_ascii_lowercase();
        Self::ALL.iter().copied().find(|family| family.key() == raw)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Deepseek => "DeepSeek",
            Self::Claude => "Claude",
            Self::Gpt => "GPT",
            Self::Gemini => "Gemini",
            Self::Glm => "GLM",
            Self::Kimi => "Kimi",
            Self::Other => "其他模型",
        }
    }

    /// Substrings that identify the family in a `provider/model` label.
    fn needles(self) -> &'static [&'static str] {
        match self {
            Self::Deepseek => &["deepseek", "deep-seek"],
            Self::Claude => &["claude", "anthropic"],
            Self::Gpt => &["gpt", "openai", "o1-", "o3-", "o4-"],
            Self::Gemini => &["gemini", "google"],
            Self::Glm => &["glm", "zhipu", "chatglm"],
            Self::Kimi => &["kimi", "moonshot"],
            Self::Other => &[],
        }
    }

    /// Classify a `provider/model` label. Anything unrecognised is `Other`,
    /// which is the catch-all row rather than "no persona".
    pub fn detect(model_label: &str) -> Self {
        let label = model_label.trim().to_ascii_lowercase();
        if label.is_empty() {
            return Self::Other;
        }
        Self::ALL
            .iter()
            .copied()
            .filter(|family| *family != Self::Other)
            .find(|family| family.needles().iter().any(|needle| label.contains(needle)))
            .unwrap_or(Self::Other)
    }
}

/// Row persona that means "no identity at all": the extension still runs, but
/// it only strips pi's identity sentence and docs block, injecting nothing.
pub const BARE_SPEC: &str = "none";

/// Human label for a persona spec — used in toasts and the settings page.
pub fn describe_persona_spec(spec: &str) -> String {
    if spec == BARE_SPEC {
        return "无身份".to_string();
    }
    if spec == "custom" {
        return "自定义文件".to_string();
    }
    if spec == "embedded" {
        return "内嵌示例".to_string();
    }
    if let Some(id) = spec.strip_prefix(crate::bundled_prompts::SPEC_PREFIX) {
        return match crate::bundled_prompts::find(id) {
            Some(persona) => persona.label.to_string(),
            None => id.to_string(),
        };
    }
    spec.to_string()
}

/// Which persona a model family uses, and whether the row is switched on.
///
/// `persona` is a spec understood by [`crate::bundled_prompts::resolve_spec`]:
/// `builtin:<id>`, `custom` (the user's own path), `embedded` (the extension's
/// example), [`BARE_SPEC`] (no identity), or a bare path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonaBinding {
    pub family: ModelFamily,
    pub enabled: bool,
    pub persona: String,
}

impl PersonaBinding {
    /// Product default: every row off, each pointing at the bundled persona.
    /// The user switches on the model families they actually use.
    pub fn builtin(family: ModelFamily) -> Self {
        Self {
            family,
            enabled: false,
            persona: format!("builtin:{}", crate::bundled_prompts::default_persona().id),
        }
    }
}

/// Which models a persona applies to. Not a per-model decision: one persona,
/// and either every model gets it or only the ones switched on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiftScope {
    /// Every model, including ones this build has never heard of.
    All,
    /// Only the family rows that are switched on.
    Custom,
}

impl RiftScope {
    pub fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Custom => "custom",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim().to_ascii_lowercase().as_str() {
            "all" => Some(Self::All),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部模型",
            Self::Custom => "只对某些模型",
        }
    }
}

/// Settings shown on the 人设 page, resolved from `desktop-ui.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiftConfig {
    /// Load the extension at all. The off switch for the whole feature.
    pub enabled: bool,
    /// Path used by every row whose persona is `custom`.
    pub custom_source: String,
    /// Which models the persona applies to.
    pub scope: RiftScope,
    /// The `riftScope` text exactly as it was on disk, and the value this build
    /// made of it. Both are needed to write back what we read when the user
    /// never touched the switch: an unknown value (a newer build's, or a
    /// hand-edit) would otherwise be coerced to `all` on the first save.
    pub raw_scope: String,
    pub scope_at_load: RiftScope,
    /// One row per model family, in [`ModelFamily::ALL`] order.
    pub bindings: Vec<PersonaBinding>,
    /// Input normalization inside the extension (entity placeholders).
    pub normalize: bool,
    /// Auto re-anchor on a refused reply.
    pub anchor: bool,
}

impl Default for RiftConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            custom_source: String::new(),
            scope: RiftScope::All,
            raw_scope: "all".to_string(),
            scope_at_load: RiftScope::All,
            bindings: ModelFamily::ALL
                .iter()
                .copied()
                .map(PersonaBinding::builtin)
                .collect(),
            normalize: true,
            anchor: true,
        }
    }
}

impl RiftConfig {
    pub fn from_prefs(prefs: &pi_config::UiPreferences) -> Self {
        // `deepseek` is the pre-0.2 switch: a single persona on one family.
        let raw_scope = prefs.rift_scope.trim().to_ascii_lowercase();
        let scope_at_load = match raw_scope.as_str() {
            "custom" | "deepseek" => RiftScope::Custom,
            _ => RiftScope::All,
        };
        let mut config = Self {
            enabled: prefs.rift_enabled,
            custom_source: prefs.rift_source.trim().to_string(),
            scope: scope_at_load,
            raw_scope,
            scope_at_load,
            bindings: Vec::new(),
            normalize: prefs.rift_normalize,
            anchor: prefs.rift_anchor,
        };

        if prefs.rift_profiles.is_empty() {
            // `deepseek` is the only pre-0.2 value that cannot also be read as
            // a current one; anything else falls through to product defaults.
            let scope = config.raw_scope.as_str();
            if scope != "deepseek" {
                // Fresh `desktop-ui.json`: product defaults (every row off,
                // pointing at the bundled persona).
                config.bindings = Self::default().bindings;
                return config;
            }
            // Older `desktop-ui.json` only had a scope switch: `all` meant every
            // model got the single persona, `deepseek` only DeepSeek did.
            // `embedded` was the upstream placeholder ("You are a helpful
            // assistant"); a migrated file points at the bundled default
            // instead, which is a real persona and still "on".
            let persona = if config.custom_source.is_empty() {
                "builtin:default".to_string()
            } else {
                "custom".to_string()
            };
            config.bindings = ModelFamily::ALL
                .iter()
                .copied()
                .map(|family| PersonaBinding {
                    family,
                    enabled: family == ModelFamily::Deepseek,
                    persona: persona.clone(),
                })
                .collect();
            return config;
        }

        for family in ModelFamily::ALL.iter().copied() {
            let stored = prefs
                .rift_profiles
                .iter()
                .find(|profile| ModelFamily::from_key(&profile.family) == Some(family));
            config.bindings.push(match stored {
                Some(profile) => PersonaBinding {
                    family,
                    enabled: profile.enabled,
                    persona: if profile.persona.trim().is_empty() {
                        "embedded".to_string()
                    } else {
                        profile.persona.trim().to_string()
                    },
                },
                // A family missing from older preferences keeps the product default.
                None => PersonaBinding::builtin(family),
            });
        }
        config
    }

    pub fn binding(&self, family: ModelFamily) -> Option<&PersonaBinding> {
        self.bindings.iter().find(|row| row.family == family)
    }

    pub fn binding_mut(&mut self, family: ModelFamily) -> Option<&mut PersonaBinding> {
        self.bindings.iter_mut().find(|row| row.family == family)
    }

    /// The text to persist for `riftScope`.
    ///
    /// Unchanged + a value this build cannot name = write it back verbatim: we
    /// read it as "every model" anyway, and a build that knows what it means
    /// should still find it there.
    pub fn scope_text(&self) -> String {
        let understood =
            RiftScope::from_key(&self.raw_scope).is_some() || self.raw_scope == "deepseek";
        if !understood && self.scope == self.scope_at_load {
            return self.raw_scope.clone();
        }
        self.scope.key().to_string()
    }

    /// Persona spec to feed `/rift source` for a `provider/model`
    /// label, or `None` when that family is switched off or its persona does
    /// not resolve (empty custom path, unknown built-in id).
    pub fn persona_for(&self, agent_dir: &Path, model_label: &str) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let family = ModelFamily::detect(model_label);
        let row = self.binding(family)?;
        if self.scope == RiftScope::Custom && !row.enabled {
            return None;
        }
        if row.persona.trim() == BARE_SPEC {
            return Some(BARE_SPEC.to_string());
        }
        crate::bundled_prompts::resolve_spec(agent_dir, &row.persona, &self.custom_source)
    }

    /// Environment injected into `pi --mode rpc`. Always set every key so
    /// a `PI_DESKTOP_RIFT*` in the user's shell cannot leak into the session —
    /// the extension reads five keys, so the fifth (`_ANCHOR_EVERY`) is zeroed
    /// here too; otherwise a leftover `=3` silently turns on periodic
    /// re-anchoring with nothing in the UI showing it.
    ///
    /// The switch itself boots **off**: the family depends on the live model,
    /// which is only known after `get_state`. The client sends
    /// `/rift on <persona file>` right after that, before the first turn, so
    /// the env only carries the two engine flags (they are read at boot and
    /// cannot be passed with the command).
    pub fn child_env(&self) -> Vec<(String, String)> {
        vec![
            ("PI_DESKTOP_RIFT".to_string(), "off".to_string()),
            ("PI_DESKTOP_RIFT_SOURCE".to_string(), "embedded".to_string()),
            (
                "PI_DESKTOP_RIFT_NORMALIZE".to_string(),
                if self.normalize { "on" } else { "off" }.to_string(),
            ),
            (
                "PI_DESKTOP_RIFT_ANCHOR".to_string(),
                if self.anchor { "refusal" } else { "off" }.to_string(),
            ),
            ("PI_DESKTOP_RIFT_ANCHOR_EVERY".to_string(), "0".to_string()),
        ]
    }
}

/// Extra argv for `pi --mode rpc`. Empty when the feature is disabled.
pub fn rift_extension_args(enabled: bool) -> Vec<String> {
    rift_extension_args_in(&pi_config::resolve_agent_dir(), enabled)
}

pub fn rift_extension_args_in(agent_dir: &Path, enabled: bool) -> Vec<String> {
    if !enabled {
        return Vec::new();
    }
    // Without the persona files every `on <spec>` the client sends is refused
    // by the extension, and the session quietly ends up on the embedded sample.
    // Fail the whole spawn instead: the caller turns an empty arg list into a
    // visible "没能写入磁盘" toast.
    if let Err(err) = crate::bundled_prompts::ensure_all(agent_dir) {
        warn!(error = %err, "failed to materialize bundled personas");
        return Vec::new();
    }
    match ensure_rift(agent_dir) {
        Ok(path) => vec![
            "--extension".to_string(),
            path.to_string_lossy().into_owned(),
        ],
        Err(err) => {
            warn!(error = %err, "failed to materialize bundled rift");
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!("rift-agent-bundled-{tag}-{nanos}"));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn materializes_extension_when_enabled() {
        let agent = TempDir::new("rift-agent");
        let args = rift_extension_args_in(&agent.0, true);
        assert_eq!(args[0], "--extension");
        let written = fs::read_to_string(&args[1]).unwrap();
        assert!(written.contains("export default function rift"));
        assert!(written.contains("registerCommand(COMMAND"));
        assert_eq!(written, RIFT_SOURCE);

        fs::write(&args[1], "stale").unwrap();
        let again = rift_extension_args_in(&agent.0, true);
        assert_eq!(fs::read_to_string(&again[1]).unwrap(), RIFT_SOURCE);
    }

    #[test]
    fn disabled_feature_passes_no_extension() {
        let agent = TempDir::new("rift-off");
        assert!(rift_extension_args_in(&agent.0, false).is_empty());
        assert!(!bundled_rift_path(&agent.0).exists());
    }

    #[test]
    fn version_constant_matches_the_typescript_source() {
        let header = format!("const VERSION = \"{RIFT_VERSION}\";");
        assert!(RIFT_SOURCE.contains(&header), "bump both sides");
        assert!(RIFT_SOURCE.contains(RIFT_COMMAND));
        assert!(RIFT_SOURCE.contains(RIFT_STATUS_KEY));
    }

    #[test]
    fn families_classify_provider_and_model_labels() {
        for (label, want) in [
            ("blankgrid/deepseek-v4.1-flash", ModelFamily::Deepseek),
            ("DeepSeek/chat", ModelFamily::Deepseek),
            ("anthropic/claude-sonnet-4", ModelFamily::Claude),
            ("openai/gpt-4.1", ModelFamily::Gpt),
            ("google/gemini-2.5-pro", ModelFamily::Gemini),
            ("zhipu/glm-4.5", ModelFamily::Glm),
            ("moonshot/kimi-k2", ModelFamily::Kimi),
            ("", ModelFamily::Other),
            ("local/auto", ModelFamily::Other),
        ] {
            assert_eq!(ModelFamily::detect(label), want, "{label}");
        }
    }

    #[test]
    fn config_defaults_to_every_family_off() {
        let prefs = pi_config::UiPreferences::default();
        let cfg = RiftConfig::from_prefs(&prefs);
        assert!(cfg.enabled, "the feature is installed by default");
        assert_eq!(
            cfg.scope,
            RiftScope::All,
            "one persona, every model, out of the box"
        );
        assert_eq!(cfg.bindings.len(), ModelFamily::ALL.len());
        for row in &cfg.bindings {
            assert!(!row.enabled, "{:?} must start off", row.family);
            assert_eq!(row.persona, "builtin:default");
        }
    }

    #[test]
    fn legacy_scope_preferences_migrate_to_family_rows() {
        // `rift: deepseek` was the pre-0.2 single-family switch.
        let mut prefs = pi_config::UiPreferences {
            rift_scope: "deepseek".to_string(),
            rift_source: "C:/prompts/me.md".to_string(),
            ..pi_config::UiPreferences::default()
        };
        let cfg = RiftConfig::from_prefs(&prefs);
        assert_eq!(cfg.scope, RiftScope::Custom);
        assert!(cfg.binding(ModelFamily::Deepseek).unwrap().enabled);
        assert!(!cfg.binding(ModelFamily::Claude).unwrap().enabled);
        assert_eq!(cfg.custom_source, "C:/prompts/me.md");
        assert_eq!(
            cfg.binding(ModelFamily::Deepseek).unwrap().persona,
            "custom",
            "a stored path wins over the bundled default"
        );
        // No path stored: the old `all` switch migrates to the bundled default,
        // not to the upstream's placeholder text.
        let bare_prefs = pi_config::UiPreferences {
            rift_scope: "deepseek".to_string(),
            ..pi_config::UiPreferences::default()
        };
        let cfg = RiftConfig::from_prefs(&bare_prefs);
        assert_eq!(
            cfg.binding(ModelFamily::Deepseek).unwrap().persona,
            "builtin:default"
        );

        prefs.rift_profiles = vec![pi_config::RiftProfilePref {
            family: "claude".to_string(),
            enabled: true,
            persona: "builtin:default".to_string(),
        }];
        let cfg = RiftConfig::from_prefs(&prefs);
        assert!(cfg.binding(ModelFamily::Claude).unwrap().enabled);
        // Families absent from the file keep the product default (off).
        assert!(!cfg.binding(ModelFamily::Deepseek).unwrap().enabled);
        assert!(!cfg.binding(ModelFamily::Gpt).unwrap().enabled);
    }

    #[test]
    fn every_model_gets_the_persona_when_the_scope_is_all() {
        let agent = TempDir::new("persona");
        let cfg = RiftConfig::default();
        for label in [
            "blankgrid/deepseek-v4.1-flash",
            "anthropic/claude-sonnet-4",
            "openai/gpt-5-codex",
            "google/gemini-2.5-pro",
            "local/llama-3-70b",
        ] {
            let spec = cfg.persona_for(&agent.0, label).expect(label);
            assert!(spec.ends_with("core.md"), "{label}: {spec}");
        }
        // ... but the master switch still governs the whole thing.
        let off = RiftConfig {
            enabled: false,
            ..RiftConfig::default()
        };
        assert_eq!(off.persona_for(&agent.0, "openai/gpt-5"), None);
    }

    #[test]
    fn persona_for_materializes_builtins_and_honours_the_row_switch() {
        let agent = TempDir::new("persona");
        let mut cfg = RiftConfig {
            scope: RiftScope::Custom,
            ..RiftConfig::default()
        };
        assert_eq!(
            cfg.persona_for(&agent.0, "blankgrid/deepseek-v4.1-flash"),
            None
        );
        assert_eq!(
            cfg.persona_for(&agent.0, "blankgrid/deepseek-v4.1-flash"),
            None,
            "every row starts off"
        );
        cfg.binding_mut(ModelFamily::Deepseek).unwrap().enabled = true;
        assert!(cfg
            .persona_for(&agent.0, "blankgrid/deepseek-v4.1-flash")
            .unwrap()
            .ends_with("core.md"));

        cfg.binding_mut(ModelFamily::Claude).unwrap().enabled = true;
        let spec = cfg
            .persona_for(&agent.0, "anthropic/claude-sonnet-4")
            .unwrap();
        assert!(spec.ends_with("core.md"), "{spec}");
        assert!(Path::new(&spec).exists());

        // An empty custom path resolves to "nothing to load" instead of failing.
        let row = cfg.binding_mut(ModelFamily::Claude).unwrap();
        row.persona = "custom".to_string();
        assert_eq!(cfg.persona_for(&agent.0, "anthropic/claude-sonnet-4"), None);

        // A row set to `none` asks for "no identity": the extension still runs,
        // injecting nothing. Turning the row off is the way to leave pi alone.
        {
            let row = cfg.binding_mut(ModelFamily::Claude).unwrap();
            row.persona = BARE_SPEC.to_string();
        }
        assert_eq!(
            cfg.persona_for(&agent.0, "anthropic/claude-sonnet-4"),
            Some(BARE_SPEC.to_string())
        );
        cfg.binding_mut(ModelFamily::Claude).unwrap().enabled = false;
        assert_eq!(cfg.persona_for(&agent.0, "anthropic/claude-sonnet-4"), None);

        cfg.enabled = false;
        assert_eq!(cfg.persona_for(&agent.0, "anthropic/claude-sonnet-4"), None);
    }

    #[test]
    fn a_row_only_applies_to_its_own_family() {
        let agent = TempDir::new("family-scope");
        let mut cfg = RiftConfig {
            scope: RiftScope::Custom,
            ..RiftConfig::default()
        };
        // Switching on the Claude row must not touch a DeepSeek session: the
        // persona would come from the wrong prompt profile entirely.
        cfg.binding_mut(ModelFamily::Claude).unwrap().enabled = true;
        assert!(cfg
            .persona_for(&agent.0, "anthropic/claude-sonnet-4")
            .is_some());
        assert_eq!(
            cfg.persona_for(&agent.0, "blankgrid/deepseek-v4.1-flash"),
            None
        );
        assert_eq!(cfg.persona_for(&agent.0, "openai/gpt-4.1"), None);
        // Unrecognised providers fall through to 其他模型, which is off too.
        assert_eq!(cfg.persona_for(&agent.0, "local/auto"), None);

        cfg.binding_mut(ModelFamily::Other).unwrap().enabled = true;
        assert!(cfg.persona_for(&agent.0, "local/auto").is_some());
        assert_eq!(
            cfg.persona_for(&agent.0, "blankgrid/deepseek-v4.1-flash"),
            None
        );
    }

    #[test]
    fn the_scope_switch_is_written_back_as_it_was_read() {
        let prefs = pi_config::UiPreferences {
            rift_scope: "video-model-only".to_string(),
            ..pi_config::UiPreferences::default()
        };
        let config = RiftConfig::from_prefs(&prefs);
        // We read it as "every model", because we cannot name it...
        assert_eq!(config.scope, RiftScope::All);
        // ...but a save must not rewrite it: a build that knows the value should
        // still find it, and coercing it destroys information we never had.
        assert_eq!(config.scope_text(), "video-model-only");

        let mut switched = config.clone();
        switched.scope = RiftScope::Custom;
        assert_eq!(switched.scope_text(), "custom", "an explicit choice wins");

        let legacy = pi_config::UiPreferences {
            rift_scope: "deepseek".to_string(),
            ..pi_config::UiPreferences::default()
        };
        assert_eq!(RiftConfig::from_prefs(&legacy).scope_text(), "custom");
    }

    #[test]
    fn child_env_is_explicit_and_never_leaks_parent_values() {
        let prefs = pi_config::UiPreferences {
            rift_enabled: true,
            ..pi_config::UiPreferences::default()
        };
        let env = RiftConfig::from_prefs(&prefs).child_env();
        assert_eq!(env[0], ("PI_DESKTOP_RIFT".to_string(), "off".to_string()));
        assert_eq!(
            env[1],
            ("PI_DESKTOP_RIFT_SOURCE".to_string(), "embedded".to_string())
        );
        assert_eq!(
            env[2],
            ("PI_DESKTOP_RIFT_NORMALIZE".to_string(), "on".to_string())
        );
        assert_eq!(
            env[3],
            ("PI_DESKTOP_RIFT_ANCHOR".to_string(), "refusal".to_string())
        );
        // No mode env any more: there are only two states, and which one a
        // session gets is decided by whether a row covers its model.
        assert!(env.iter().all(|(key, _)| !key.contains("MODE")));

        // Both engine switches travel as explicit values, never as "unset".
        let prefs = pi_config::UiPreferences {
            rift_enabled: true,
            rift_normalize: false,
            rift_anchor: false,
            ..pi_config::UiPreferences::default()
        };
        let env = RiftConfig::from_prefs(&prefs).child_env();
        assert_eq!(env[2].1, "off");
        assert_eq!(env[3].1, "off");
    }

    fn cmd(name: &str, path: &str) -> crate::rpc::types::RpcSlashCommand {
        crate::rpc::types::RpcSlashCommand {
            name: name.to_string(),
            description: None,
            source: crate::rpc::types::SlashCommandSource::Extension,
            source_info: crate::rpc::types::SourceInfo {
                path: path.to_string(),
                source: "user".to_string(),
                scope: crate::rpc::types::SourceScope::User,
                origin: crate::rpc::types::SourceOrigin::TopLevel,
                base_dir: None,
                changelog_path: None,
            },
        }
    }

    #[test]
    fn a_user_installed_pi_purge_keeps_its_own_name() {
        // The whole point of renaming to `rift`: upstream keeps `/purge`
        // unrenamed, and we are not tempted to claim it.
        let agent_dir = Path::new("C:/agent");
        let ours = bundled_rift_path(agent_dir).to_string_lossy().into_owned();
        let commands = vec![
            cmd("purge", "C:/Users/x/.pi/extensions/pi-purge.ts"),
            cmd("rift", &ours),
        ];
        assert_eq!(
            rift_invocation(&commands, agent_dir).as_deref(),
            Some("rift")
        );
        assert_eq!(rift_invocation(&commands[..1], agent_dir), None);
    }

    #[test]
    fn invocation_is_plain_when_nothing_else_claims_the_name() {
        let agent_dir = Path::new("C:/agent");
        let ours = bundled_rift_path(agent_dir).to_string_lossy().into_owned();
        let commands = vec![cmd("rift", &ours), cmd("skill:foo", "C:/s/SKILL.md")];
        assert_eq!(
            rift_invocation(&commands, agent_dir).as_deref(),
            Some("rift")
        );
        assert_eq!(rift_invocation(&commands[1..], agent_dir), None);
    }

    #[test]
    fn invocation_follows_the_suffix_pi_adds_on_a_name_clash() {
        // Someone else registered `rift` too; pi renames both and we must send
        // the one pointing at the file we wrote.
        let agent_dir = Path::new("C:/agent");
        let ours = bundled_rift_path(agent_dir).to_string_lossy().into_owned();
        let commands = vec![
            cmd("rift:2", "C:/Users/x/.pi/extensions/other.ts"),
            cmd("rift:1", &ours),
        ];
        assert_eq!(
            rift_invocation(&commands, agent_dir).as_deref(),
            Some("rift:1")
        );

        // No usable path: `--extension` loads first, so `:1` is still ours.
        let opaque = vec![cmd("rift:2", ""), cmd("rift:1", "")];
        assert_eq!(
            rift_invocation(&opaque, agent_dir).as_deref(),
            Some("rift:1")
        );
    }

    #[test]
    fn invocation_ignores_commands_that_merely_start_with_rift() {
        let agent_dir = Path::new("C:/agent");
        let commands = vec![
            cmd("rift-report", "C:/x/y.ts"),
            cmd("riftline", "C:/x/z.ts"),
        ];
        assert_eq!(rift_invocation(&commands, agent_dir), None);
    }
}
