use anyhow::{anyhow, Context, Result};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const ENV_AGENT_DIR: &str = "PI_CODING_AGENT_DIR";
const DEFAULT_CONFIG_DIR: &str = ".pi";
const DEFAULT_AGENT_SUBDIR: &str = "agent";

const SETTINGS_FILE: &str = "settings.json";
/// pi 把项目授权结论存在这里（`{<绝对路径>: true|false}`）。
const TRUST_FILE: &str = "trust.json";
#[allow(dead_code)]
const AUTH_FILE: &str = "auth.json";
const MODELS_FILE: &str = "models.json";
const MCP_FILE: &str = "mcp.json";
/// Desktop-only UI state (appearance + pane widths). Kept separate from
/// `settings.json` so the `pi` CLI never sees fields it does not understand.
const DESKTOP_UI_FILE: &str = "desktop-ui.json";

// ============================================================================
// Agent Directory Resolution
// ============================================================================

/// Resolve the pi agent directory from `PI_CODING_AGENT_DIR` or `~/.pi/agent`.
///
/// Reads `PI_CODING_AGENT_DIR` on every call (never cached) to match `pi` CLI behavior.
pub fn resolve_agent_dir() -> PathBuf {
    if let Ok(raw) = std::env::var(ENV_AGENT_DIR) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return expand_tilde(trimmed);
        }
    }

    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(DEFAULT_CONFIG_DIR)
        .join(DEFAULT_AGENT_SUBDIR)
}

fn expand_tilde(raw: &str) -> PathBuf {
    if raw == "~" {
        return dirs::home_dir().unwrap_or_else(|| PathBuf::from("~"));
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(raw)
}

// ============================================================================
// Public Data Types
// ============================================================================

/// Subset of `<agentDir>/settings.json` managed by the desktop settings UI.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PiSettings {
    pub default_provider: Option<String>,
    pub default_model: Option<String>,
    pub default_thinking_level: Option<String>,
    pub http_proxy: Option<String>,
}

/// Partial update for `<agentDir>/settings.json`.
///
/// - `None`: leave field unchanged in `settings.json`.
/// - `Some(None)`: remove the key from `settings.json`.
/// - `Some(Some(value))`: set the key to `value` (empty/whitespace-only removes the key).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PiSettingsPatch {
    pub default_provider: Option<Option<String>>,
    pub default_model: Option<Option<String>>,
    pub default_thinking_level: Option<Option<String>>,
    pub http_proxy: Option<Option<String>>,
}

/// Non-secret credential status for one provider in `<agentDir>/auth.json`.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthStatus {
    pub provider: String,
    pub has_key: bool,
    pub auth_type: String,
}

/// One model definition inside a custom provider entry in `<agentDir>/models.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomModelConfig {
    pub id: String,
    pub name: Option<String>,
    pub reasoning: bool,
    pub context_window: Option<u64>,
}

/// One custom provider entry inside `<agentDir>/models.json`'s `providers` map.
///
/// `api_key` is intentionally omitted (`None`) when loaded from disk so literal
/// secrets are never casually exposed; `has_api_key` reports whether one is stored.
/// When upserting:
/// - `api_key: None` preserves any existing `apiKey` stored in `models.json`.
/// - `api_key: Some("")` removes `apiKey`.
/// - `api_key: Some(non_empty)` sets `apiKey`.
#[derive(Clone, PartialEq, Eq)]
pub struct CustomProviderConfig {
    pub name: String,
    pub base_url: Option<String>,
    pub has_api_key: bool,
    pub api_key: Option<String>,
    pub api: Option<String>,
    pub models: Vec<CustomModelConfig>,
}

impl fmt::Debug for CustomProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomProviderConfig")
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("has_api_key", &self.has_api_key)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("api", &self.api)
            .field("models", &self.models)
            .finish()
    }
}

/// One MCP server entry from `<agentDir>/mcp.json` (global) or `<cwd>/.pi/mcp.json` (project).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServerEntry {
    pub name: String,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub url: Option<String>,
    pub description: Option<String>,
    pub enabled: bool,
    /// Environment variable names only; values never leave `mcp.json`.
    pub env_keys: Vec<String>,
    pub cwd: Option<String>,
    /// Tool exposure: `codemode` (pi's default) / `deferred` / `direct` / `hidden`.
    pub exposure: Option<String>,
    pub scope: ResourceScope,
    pub source_path: PathBuf,
    /// A project entry that only overrides `enabled` / `exposure` of a global server.
    pub overridden: bool,
    /// The file named `enabled` at all. Absent means "inherit the global value"
    /// for a project override, which is not the same as `true`.
    pub enabled_explicit: bool,
}

impl Default for McpServerEntry {
    fn default() -> Self {
        Self {
            name: String::new(),
            command: None,
            args: Vec::new(),
            url: None,
            description: None,
            enabled: true,
            env_keys: Vec::new(),
            cwd: None,
            exposure: None,
            scope: ResourceScope::Global,
            source_path: PathBuf::new(),
            overridden: false,
            enabled_explicit: false,
        }
    }
}

impl McpServerEntry {
    /// `http` when the entry talks to a URL, `stdio` when it spawns a command.
    pub fn transport(&self) -> &'static str {
        if self.url.is_some() {
            "http"
        } else {
            "stdio"
        }
    }

    /// The exposure pi connects this server with; `codemode` is pi's default.
    pub fn exposure_label(&self) -> &str {
        match self.exposure.as_deref() {
            Some(value) if !value.trim().is_empty() => value,
            _ => "codemode",
        }
    }

    /// `command arg1 arg2` for stdio servers.
    pub fn command_line(&self) -> Option<String> {
        let command = self.command.as_deref()?;
        if self.args.is_empty() {
            Some(command.to_string())
        } else {
            Some(format!("{} {}", command, self.args.join(" ")))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DiscoveredResourceKind {
    Extension,
    Skill,
    Agent,
    NpmPackage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResourceScope {
    Global,
    Project,
}

/// A discovered extension, skill, agent, or npm package from `<agentDir>` or `<cwd>/.pi`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredResource {
    pub name: String,
    pub kind: DiscoveredResourceKind,
    pub scope: ResourceScope,
    pub path: PathBuf,
    pub description: Option<String>,
    pub enabled: bool,
}

// ============================================================================
// desktop-ui.json (desktop-only UI preferences)
// ============================================================================

/// One row of Settings → 人设: a model family, its switch, and its persona.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiftProfilePref {
    /// `deepseek` / `claude` / `gpt` / `gemini` / `glm` / `kimi` / `other`.
    pub family: String,
    pub enabled: bool,
    /// `builtin:<id>`, `custom`, `embedded`, or a bare path.
    pub persona: String,
}

/// What closing the main window should do.
///
/// `Ask` is the unsaved default: the first close (and any later close while
/// this is still selected) shows the quit / tray confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CloseAction {
    #[default]
    Ask,
    Quit,
    Tray,
}

impl CloseAction {
    /// Stable lowercase key written to `desktop-ui.json`.
    pub fn as_key(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Quit => "quit",
            Self::Tray => "tray",
        }
    }

    /// Parse a persisted key. Unknown values fall back to asking again.
    pub fn from_key(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "quit" | "exit" => Self::Quit,
            "tray" | "minimize" | "hide" => Self::Tray,
            _ => Self::Ask,
        }
    }

    pub fn segment_index(self) -> usize {
        match self {
            Self::Ask => 0,
            Self::Quit => 1,
            Self::Tray => 2,
        }
    }
}

/// Persisted desktop UI preferences.
///
/// `font_scale` mirrors `ui::settings_modal::UiFontScale` as a lowercase string
/// (`"compact" | "default" | "comfortable"`) to keep this module free of UI
/// dependencies.
#[derive(Debug, Clone, PartialEq)]
pub struct UiPreferences {
    pub dark_mode: bool,
    pub font_scale: String,
    pub sidebar_width: Option<f32>,
    pub inspector_width: Option<f32>,
    /// Close-button behaviour. Persisted as `closeAction`.
    pub close_action: CloseAction,
    /// Master switch for the bundled rift extension.
    pub rift_enabled: bool,
    /// Path used by rows whose persona is `custom`.
    pub rift_source: String,
    /// Per-model-family persona rows. Empty means "use the product defaults".
    pub rift_profiles: Vec<RiftProfilePref>,
    /// Input normalization: swap named entities for placeholders before the model sees them.
    pub rift_normalize: bool,
    /// Re-anchor: judge every reply, and continue once when it is a refusal.
    pub rift_anchor: bool,
    /// Legacy pre-0.2 switch (`deepseek` | `all` | `none`), migrated on load.
    pub rift_scope: String,
    /// Bundled `re-handbook` skill pack (EXE/APK reverse engineering).
    pub re_handbook: bool,
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            dark_mode: false,
            font_scale: "default".to_string(),
            sidebar_width: None,
            inspector_width: None,
            rift_enabled: true,
            rift_source: String::new(),
            rift_profiles: Vec::new(),
            rift_normalize: true,
            rift_anchor: true,
            rift_scope: "all".to_string(),
            re_handbook: true,
            close_action: CloseAction::Ask,
        }
    }
}

impl UiPreferences {
    fn from_object(obj: &Map<String, Value>) -> Self {
        let mut prefs = Self::default();
        if let Some(dark) = obj.get("darkMode").and_then(|v| v.as_bool()) {
            prefs.dark_mode = dark;
        }
        if let Some(scale) = obj.get("fontScale").and_then(|v| v.as_str()) {
            let scale = scale.trim().to_ascii_lowercase();
            if !scale.is_empty() {
                prefs.font_scale = scale;
            }
        }
        prefs.sidebar_width = read_non_empty_f32(obj, "sidebarWidth");
        prefs.inspector_width = read_non_empty_f32(obj, "inspectorWidth");
        // Keys have been renamed twice: `desktopPurge*` (pre-0.2) -> `purge*`
        // (0.2-0.6) -> `rift*` (project renamed to rift-agent). The first name
        // in each list wins; older ones are still honoured so an existing
        // `desktop-ui.json` keeps its switches. Writes only use the first.
        let flag = |names: &[&str]| renamed(obj, names).and_then(|v| v.as_bool());
        let text = |names: &[&str]| renamed(obj, names).and_then(|v| v.as_str());
        let list = |names: &[&str]| renamed(obj, names).and_then(|v| v.as_array());
        if let Some(enabled) = flag(&["riftEnabled", "purgeEnabled", "desktopPurgeEnabled"]) {
            prefs.rift_enabled = enabled;
        }
        if let Some(scope) = text(&["riftScope", "purgeScope", "desktopPurgeScope"]) {
            let scope = scope.trim().to_ascii_lowercase();
            if !scope.is_empty() {
                prefs.rift_scope = scope;
            }
        }
        if let Some(normalize) = flag(&["riftNormalize", "purgeNormalize", "desktopPurgeNormalize"])
        {
            prefs.rift_normalize = normalize;
        }
        if let Some(on) = flag(&["reHandbook", "desktopReHandbook"]) {
            prefs.re_handbook = on;
        }
        if let Some(anchor) = flag(&["riftAnchor", "purgeAnchor", "desktopPurgeAnchor"]) {
            prefs.rift_anchor = anchor;
        }
        if let Some(source) = text(&["riftSource", "purgeSource", "desktopPurgeSource"]) {
            prefs.rift_source = source.trim().to_string();
        }
        if let Some(action) = text(&["closeAction", "desktopCloseAction"]) {
            prefs.close_action = CloseAction::from_key(action);
        }
        if let Some(profiles) = list(&["riftProfiles", "purgeProfiles", "desktopPurgeProfiles"]) {
            prefs.rift_profiles = profiles
                .iter()
                .filter_map(|entry| {
                    let entry = entry.as_object()?;
                    let family = entry.get("family").and_then(|v| v.as_str())?.trim();
                    if family.is_empty() {
                        return None;
                    }
                    Some(RiftProfilePref {
                        family: family.to_ascii_lowercase(),
                        enabled: entry
                            .get("enabled")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        persona: entry
                            .get("persona")
                            .and_then(|v| v.as_str())
                            .unwrap_or("builtin:default")
                            .trim()
                            .to_string(),
                    })
                })
                .collect();
        }
        prefs
    }

    fn to_object(&self) -> Map<String, Value> {
        let mut obj = Map::new();
        obj.insert("darkMode".to_string(), Value::Bool(self.dark_mode));
        obj.insert(
            "closeAction".to_string(),
            Value::String(self.close_action.as_key().to_string()),
        );
        obj.insert(
            "fontScale".to_string(),
            Value::String(self.font_scale.clone()),
        );
        if let Some(width) = self.sidebar_width {
            obj.insert("sidebarWidth".to_string(), json_f32(width));
        }
        if let Some(width) = self.inspector_width {
            obj.insert("inspectorWidth".to_string(), json_f32(width));
        }
        obj.insert("riftEnabled".to_string(), Value::Bool(self.rift_enabled));
        obj.insert(
            "riftScope".to_string(),
            Value::String(self.rift_scope.clone()),
        );
        obj.insert(
            "riftNormalize".to_string(),
            Value::Bool(self.rift_normalize),
        );
        obj.insert("riftAnchor".to_string(), Value::Bool(self.rift_anchor));
        obj.insert("reHandbook".to_string(), Value::Bool(self.re_handbook));
        if !self.rift_source.is_empty() {
            obj.insert(
                "riftSource".to_string(),
                Value::String(self.rift_source.clone()),
            );
        }
        if !self.rift_profiles.is_empty() {
            let rows = self
                .rift_profiles
                .iter()
                .map(|profile| {
                    let mut row = Map::new();
                    row.insert("family".to_string(), Value::String(profile.family.clone()));
                    row.insert("enabled".to_string(), Value::Bool(profile.enabled));
                    row.insert(
                        "persona".to_string(),
                        Value::String(profile.persona.clone()),
                    );
                    Value::Object(row)
                })
                .collect();
            obj.insert("riftProfiles".to_string(), Value::Array(rows));
        }
        obj
    }
}

/// Path of the desktop UI preference file: `<agentDir>/desktop-ui.json`.
pub fn ui_prefs_path() -> PathBuf {
    resolve_agent_dir().join(DESKTOP_UI_FILE)
}

/// Load UI preferences, falling back to defaults when the file is missing or unreadable.
pub fn load_ui_prefs() -> UiPreferences {
    load_ui_prefs_from(&ui_prefs_path())
}

/// Load UI preferences from an explicit path. Never touches the file.
pub fn load_ui_prefs_from(path: &Path) -> UiPreferences {
    match read_json_object_or_empty(path, true) {
        Ok(obj) => UiPreferences::from_object(&obj),
        Err(err) => {
            tracing::debug!(path = %path.display(), error = %err, "failed to read desktop UI prefs");
            UiPreferences::default()
        }
    }
}

/// Load UI preferences, and say where an unreadable file was moved to.
///
/// A file that parses is loaded as-is. One that does **not** parse is renamed
/// to `<name>.bad` before defaults are returned — because the alternative is
/// worse than defaults: the app holds `UiPreferences::default()` in memory and
/// the next unrelated toggle writes it over the file, so a single corrupted
/// byte silently deletes every setting the user had. Moving the file aside
/// keeps the damaged copy reachable and makes the fresh write honest.
pub fn load_ui_prefs_checked(path: &Path) -> (UiPreferences, Option<PathBuf>) {
    if !path.exists() {
        return (UiPreferences::default(), None);
    }
    match read_json_object_or_empty(path, true) {
        Ok(obj) => (UiPreferences::from_object(&obj), None),
        Err(err) => {
            tracing::debug!(path = %path.display(), error = %err, "failed to read desktop UI prefs");
            (UiPreferences::default(), quarantine(path))
        }
    }
}

/// Move an unreadable file to a sibling `<name>.bad` (numbered if that is taken).
///
/// Best-effort: if it cannot move, the caller still runs on defaults, and the
/// next save overwrites the file — which is no worse than not trying.
fn quarantine(path: &Path) -> Option<PathBuf> {
    if !path.exists() {
        return None;
    }
    let base = format!("{}.bad", path.display());
    for attempt in 0..100 {
        let target = if attempt == 0 {
            PathBuf::from(&base)
        } else {
            PathBuf::from(format!("{base}{attempt}"))
        };
        if target.exists() {
            continue;
        }
        return match fs::rename(path, &target) {
            Ok(()) => Some(target),
            Err(err) => {
                tracing::warn!(
                    from = %path.display(),
                    to = %target.display(),
                    error = %err,
                    "could not set the unreadable UI prefs aside"
                );
                None
            }
        };
    }
    None
}

/// Persist UI preferences to `<agentDir>/desktop-ui.json` atomically.
pub fn save_ui_prefs(prefs: &UiPreferences) -> Result<()> {
    save_ui_prefs_to(&ui_prefs_path(), prefs)
}

/// Persist UI preferences to an explicit path atomically.
pub fn save_ui_prefs_to(path: &Path, prefs: &UiPreferences) -> Result<()> {
    write_json_object_atomic(path, &prefs.to_object(), false)
}

/// Read keys that were renamed on disk, newest name first.
///
/// The first name present wins; older ones are still honoured so an existing
/// `desktop-ui.json` keeps its switches after a rename. Writes only ever use
/// the newest name, so the old keys disappear on the next save.
///
/// A JSON `null` counts as absent: an editor that adds the new key as `null`
/// would otherwise shadow the old key that still holds the user's choice.
fn renamed<'a>(obj: &'a Map<String, Value>, names: &[&str]) -> Option<&'a Value> {
    names
        .iter()
        .filter_map(|name| obj.get(*name))
        .find(|value| !value.is_null())
}

/// A positive integer that may be written as `131072` or `131072.0`.
///
/// JSON has one number type; hand-edited files and other writers emit `131072.0`
/// and `Value::as_u64` returns `None` for it, silently dropping the window.
fn read_positive_u64(obj: &Map<String, Value>, key: &str) -> Option<u64> {
    let value = obj.get(key)?;
    if let Some(int) = value.as_u64() {
        return (int > 0).then_some(int);
    }
    let float = value.as_f64()?;
    (float.is_finite() && float >= 1.0).then(|| float.round() as u64)
}

fn read_non_empty_f32(obj: &Map<String, Value>, key: &str) -> Option<f32> {
    let value = obj.get(key)?;
    let num = value.as_f64()? as f32;
    if num.is_finite() && num > 0.0 {
        Some(num)
    } else {
        None
    }
}

fn json_f32(value: f32) -> Value {
    // Round to 0.1px so the JSON file stays stable across rebuilds.
    let rounded = (value * 10.0).round() / 10.0;
    serde_json::Number::from_f64(rounded as f64)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

// ============================================================================
// settings.json
// ============================================================================

/// Load settings from `<agentDir>/settings.json`. Returns defaults if the file does not exist.
pub fn load_pi_settings() -> Result<PiSettings> {
    load_pi_settings_in(&resolve_agent_dir())
}

/// Load settings from `<dir>/settings.json`.
pub fn load_pi_settings_in(agent_dir: &Path) -> Result<PiSettings> {
    let path = agent_dir.join(SETTINGS_FILE);
    let obj = read_json_object_or_empty(&path, false)?;
    Ok(extract_pi_settings(&obj))
}

/// Patch `<agentDir>/settings.json`, preserving all unknown JSON fields.
pub fn save_pi_settings_patch(patch: &PiSettingsPatch) -> Result<PiSettings> {
    save_pi_settings_patch_in(&resolve_agent_dir(), patch)
}

/// Patch `<dir>/settings.json`, preserving all unknown JSON fields.
pub fn save_pi_settings_patch_in(agent_dir: &Path, patch: &PiSettingsPatch) -> Result<PiSettings> {
    let path = agent_dir.join(SETTINGS_FILE);
    let mut obj = read_json_object_or_empty(&path, false)?;

    apply_optional_string_patch(&mut obj, "defaultProvider", &patch.default_provider);
    apply_optional_string_patch(&mut obj, "defaultModel", &patch.default_model);
    apply_optional_string_patch(
        &mut obj,
        "defaultThinkingLevel",
        &patch.default_thinking_level,
    );
    apply_optional_string_patch(&mut obj, "httpProxy", &patch.http_proxy);

    write_json_object_atomic(&path, &obj, false)?;
    Ok(extract_pi_settings(&obj))
}

fn extract_pi_settings(obj: &Map<String, Value>) -> PiSettings {
    PiSettings {
        default_provider: read_non_empty_str(obj, "defaultProvider"),
        default_model: read_non_empty_str(obj, "defaultModel"),
        default_thinking_level: read_non_empty_str(obj, "defaultThinkingLevel"),
        http_proxy: read_non_empty_str(obj, "httpProxy"),
    }
}

fn apply_optional_string_patch(
    obj: &mut Map<String, Value>,
    key: &str,
    patch: &Option<Option<String>>,
) {
    if let Some(opt_val) = patch {
        match opt_val.as_deref().map(str::trim) {
            Some(v) if !v.is_empty() => {
                obj.insert(key.to_string(), Value::String(v.to_string()));
            }
            _ => {
                obj.remove(key);
            }
        }
    }
}

// ============================================================================
// auth.json (NEVER logs or exposes secrets)
// ============================================================================

/// Load masked credential statuses from `<agentDir>/auth.json`.
///
/// Never returns or logs secret values.
#[allow(dead_code)]
pub fn load_auth_statuses() -> Result<BTreeMap<String, AuthStatus>> {
    load_auth_statuses_in(&resolve_agent_dir())
}

/// Load masked credential statuses from `<dir>/auth.json`.
#[allow(dead_code)]
pub fn load_auth_statuses_in(agent_dir: &Path) -> Result<BTreeMap<String, AuthStatus>> {
    let path = agent_dir.join(AUTH_FILE);
    let obj = read_json_object_or_empty(&path, false)?;
    let mut statuses = BTreeMap::new();

    for (provider, entry) in &obj {
        let Some(entry_obj) = entry.as_object() else {
            continue;
        };
        let auth_type = entry_obj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();

        let has_key = match auth_type.as_str() {
            "api_key" => entry_obj
                .get("key")
                .and_then(Value::as_str)
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false),
            "oauth" => {
                let has_access = entry_obj
                    .get("access")
                    .and_then(Value::as_str)
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                let has_refresh = entry_obj
                    .get("refresh")
                    .and_then(Value::as_str)
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                has_access || has_refresh
            }
            _ => false,
        };

        statuses.insert(
            provider.clone(),
            AuthStatus {
                provider: provider.clone(),
                has_key,
                auth_type,
            },
        );
    }

    Ok(statuses)
}

/// Save (or clear if empty) an API key for `provider` in `<agentDir>/auth.json`.
///
/// Preserves all other provider entries (including OAuth credentials) and any
/// extra fields on an existing `api_key` entry (such as `env`). Never logs the key.
#[allow(dead_code)]
pub fn save_provider_api_key(provider: &str, api_key: &str) -> Result<()> {
    save_provider_api_key_in(&resolve_agent_dir(), provider, api_key)
}

/// Save (or clear if empty) an API key for `provider` in `<dir>/auth.json`.
#[allow(dead_code)]
pub fn save_provider_api_key_in(agent_dir: &Path, provider: &str, api_key: &str) -> Result<()> {
    let provider_id = provider.trim();
    if provider_id.is_empty() {
        return Err(anyhow!("Provider name cannot be empty"));
    }

    let path = agent_dir.join(AUTH_FILE);
    let mut obj = read_json_object_or_empty(&path, false)?;
    let trimmed_key = api_key.trim();

    if trimmed_key.is_empty() {
        // Only remove if it's an api_key entry or missing type; do not silently wipe an OAuth entry.
        let should_remove = obj
            .get(provider_id)
            .and_then(Value::as_object)
            .and_then(|e| e.get("type"))
            .and_then(Value::as_str)
            .map(|t| t != "oauth")
            .unwrap_or(true);
        if should_remove {
            obj.remove(provider_id);
        }
    } else {
        let mut entry_obj = obj
            .get(provider_id)
            .and_then(Value::as_object)
            .filter(|e| e.get("type").and_then(Value::as_str) == Some("api_key"))
            .cloned()
            .unwrap_or_default();
        entry_obj.insert("type".to_string(), Value::String("api_key".to_string()));
        entry_obj.insert("key".to_string(), Value::String(trimmed_key.to_string()));
        obj.insert(provider_id.to_string(), Value::Object(entry_obj));
    }

    write_json_object_atomic(&path, &obj, true)?;
    Ok(())
}

// ============================================================================
// models.json
// ============================================================================

/// Load custom providers from `<agentDir>/models.json`.
pub fn load_custom_providers() -> Result<Vec<CustomProviderConfig>> {
    load_custom_providers_in(&resolve_agent_dir())
}

/// Load custom providers from `<dir>/models.json`.
pub fn load_custom_providers_in(agent_dir: &Path) -> Result<Vec<CustomProviderConfig>> {
    let path = agent_dir.join(MODELS_FILE);
    let obj = read_json_object_or_empty(&path, true)?;

    let Some(providers_obj) = obj.get("providers").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };

    let mut providers = Vec::with_capacity(providers_obj.len());
    for (name, raw_provider) in providers_obj {
        let Some(p_obj) = raw_provider.as_object() else {
            continue;
        };

        let has_api_key = p_obj
            .get("apiKey")
            .and_then(Value::as_str)
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);

        let models = p_obj
            .get("models")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        let m = item.as_object()?;
                        let id = m.get("id").and_then(Value::as_str)?.trim().to_string();
                        if id.is_empty() {
                            return None;
                        }
                        let name = read_non_empty_str(m, "name");
                        let reasoning =
                            m.get("reasoning").and_then(Value::as_bool).unwrap_or(false);
                        let context_window = read_positive_u64(m, "contextWindow");
                        Some(CustomModelConfig {
                            id,
                            name,
                            reasoning,
                            context_window,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        providers.push(CustomProviderConfig {
            name: name.clone(),
            base_url: read_non_empty_str(p_obj, "baseUrl"),
            has_api_key,
            api_key: None,
            api: read_non_empty_str(p_obj, "api"),
            models,
        });
    }

    Ok(providers)
}

/// Insert or update a custom provider in `<agentDir>/models.json`, preserving unknown keys.
pub fn upsert_custom_provider(provider: &CustomProviderConfig) -> Result<()> {
    upsert_custom_provider_in(&resolve_agent_dir(), provider)
}

/// Insert or update a custom provider in `<dir>/models.json`, preserving unknown keys.
pub fn upsert_custom_provider_in(agent_dir: &Path, provider: &CustomProviderConfig) -> Result<()> {
    let provider_name = provider.name.trim();
    if provider_name.is_empty() {
        return Err(anyhow!("Custom provider name cannot be empty"));
    }

    let path = agent_dir.join(MODELS_FILE);
    let mut root = read_json_object_or_empty(&path, true)?;

    let providers_val = root
        .entry("providers".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !providers_val.is_object() {
        *providers_val = Value::Object(Map::new());
    }
    let providers_map = providers_val
        .as_object_mut()
        .expect("providers was just ensured to be an object");

    let mut existing_provider = providers_map
        .get(provider_name)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    // Index existing model objects by id so unknown fields on models are preserved.
    let mut existing_models_by_id: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    if let Some(arr) = existing_provider.get("models").and_then(Value::as_array) {
        for item in arr {
            if let Some(m) = item.as_object() {
                if let Some(id) = m.get("id").and_then(Value::as_str) {
                    existing_models_by_id.insert(id.to_string(), m.clone());
                }
            }
        }
    }

    match provider.base_url.as_deref().map(str::trim) {
        Some(url) if !url.is_empty() => {
            existing_provider.insert("baseUrl".to_string(), Value::String(url.to_string()));
        }
        _ => {
            existing_provider.remove("baseUrl");
        }
    }

    if let Some(raw_key) = provider.api_key.as_deref() {
        let trimmed = raw_key.trim();
        if trimmed.is_empty() {
            existing_provider.remove("apiKey");
        } else {
            existing_provider.insert("apiKey".to_string(), Value::String(trimmed.to_string()));
        }
    }

    match provider.api.as_deref().map(str::trim) {
        Some(api) if !api.is_empty() => {
            existing_provider.insert("api".to_string(), Value::String(api.to_string()));
        }
        _ => {
            existing_provider.remove("api");
        }
    }

    let mut next_models = Vec::with_capacity(provider.models.len());
    for model in &provider.models {
        let id = model.id.trim();
        if id.is_empty() {
            continue;
        }
        let mut m_obj = existing_models_by_id.remove(id).unwrap_or_default();
        m_obj.insert("id".to_string(), Value::String(id.to_string()));
        match model.name.as_deref().map(str::trim) {
            Some(n) if !n.is_empty() => {
                m_obj.insert("name".to_string(), Value::String(n.to_string()));
            }
            _ => {
                m_obj.remove("name");
            }
        }
        m_obj.insert("reasoning".to_string(), Value::Bool(model.reasoning));
        match model.context_window {
            Some(cw) if cw > 0 => {
                m_obj.insert("contextWindow".to_string(), Value::from(cw));
            }
            _ => {
                m_obj.remove("contextWindow");
            }
        }
        next_models.push(Value::Object(m_obj));
    }
    existing_provider.insert("models".to_string(), Value::Array(next_models));

    providers_map.insert(provider_name.to_string(), Value::Object(existing_provider));
    write_json_object_atomic(&path, &root, true)?;
    Ok(())
}

/// Delete a custom provider by name from `<agentDir>/models.json`, preserving all other keys.
///
/// Returns `Ok(true)` if the provider existed and was removed, `Ok(false)` otherwise.
pub fn delete_custom_provider(name: &str) -> Result<bool> {
    delete_custom_provider_in(&resolve_agent_dir(), name)
}

/// Delete a custom provider by name from `<dir>/models.json`.
pub fn delete_custom_provider_in(agent_dir: &Path, name: &str) -> Result<bool> {
    let path = agent_dir.join(MODELS_FILE);
    if !path.exists() {
        return Ok(false);
    }
    let mut root = read_json_object_or_empty(&path, true)?;
    let removed = root
        .get_mut("providers")
        .and_then(Value::as_object_mut)
        .and_then(|providers| providers.remove(name))
        .is_some();

    if removed {
        write_json_object_atomic(&path, &root, true)?;
    }
    Ok(removed)
}

// ============================================================================
// mcp.json
// ============================================================================

/// Path of the global MCP config: `<agentDir>/mcp.json`.
#[allow(dead_code)]
pub fn mcp_global_path(agent_dir: &Path) -> PathBuf {
    agent_dir.join(MCP_FILE)
}

/// Path of the project MCP config: `<cwd>/.pi/mcp.json`.
pub fn mcp_project_path(cwd: &Path) -> PathBuf {
    cwd.join(DEFAULT_CONFIG_DIR).join(MCP_FILE)
}

/// Load global MCP servers from `<agentDir>/mcp.json`.
pub fn load_mcp_servers() -> Result<Vec<McpServerEntry>> {
    load_mcp_servers_in(&resolve_agent_dir())
}

/// Load global MCP servers from `<dir>/mcp.json`.
pub fn load_mcp_servers_in(agent_dir: &Path) -> Result<Vec<McpServerEntry>> {
    load_mcp_servers_at(&agent_dir.join(MCP_FILE), ResourceScope::Global)
}

/// Load MCP servers from one `mcp.json`, tagging every entry with `scope`.
pub fn load_mcp_servers_at(path: &Path, scope: ResourceScope) -> Result<Vec<McpServerEntry>> {
    let obj = read_json_object_or_empty(path, false)?;

    let Some(servers_obj) = obj.get("mcpServers").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };

    let mut servers = Vec::with_capacity(servers_obj.len());
    for (name, raw_entry) in servers_obj {
        let Some(entry_obj) = raw_entry.as_object() else {
            continue;
        };

        let command = read_non_empty_str(entry_obj, "command");
        let args = entry_obj
            .get("args")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(ToString::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let url = read_non_empty_str(entry_obj, "url");
        let description = read_non_empty_str(entry_obj, "description");
        let mut env_keys: Vec<String> = entry_obj
            .get("env")
            .and_then(Value::as_object)
            .map(|env| env.keys().cloned().collect())
            .unwrap_or_default();
        env_keys.sort();
        let exposure = read_non_empty_str(entry_obj, "exposure");
        // Matches Pi SDK semantics: absent `enabled` means enabled (`enabled !== false`).
        let enabled_raw = entry_obj.get("enabled").and_then(Value::as_bool);
        let enabled = enabled_raw.unwrap_or(true);
        // A project entry without `command` or `url` can only override a global server.
        let overridden = scope == ResourceScope::Project && command.is_none() && url.is_none();

        servers.push(McpServerEntry {
            name: name.clone(),
            command,
            args,
            url,
            description,
            enabled,
            env_keys,
            cwd: read_non_empty_str(entry_obj, "cwd"),
            exposure,
            scope,
            source_path: path.to_path_buf(),
            overridden,
            enabled_explicit: enabled_raw.is_some(),
        });
    }

    Ok(servers)
}

/// Global servers plus project entries, resolved the way pi does it:
/// a project entry that sets only `enabled` / `exposure` overrides its global twin.
pub fn load_mcp_servers_scoped(cwd: &Path) -> Vec<McpServerEntry> {
    load_mcp_servers_scoped_in(&resolve_agent_dir(), cwd)
}

/// Global servers from `agent_dir` plus project entries from `<cwd>/.pi/mcp.json`.
pub fn load_mcp_servers_scoped_in(agent_dir: &Path, cwd: &Path) -> Vec<McpServerEntry> {
    let mut servers = load_mcp_servers_in(agent_dir).unwrap_or_default();
    let project_path = mcp_project_path(cwd);
    let project = load_mcp_servers_at(&project_path, ResourceScope::Project).unwrap_or_default();

    for entry in project {
        match servers.iter().position(|base| base.name == entry.name) {
            // A project entry that names a command or a URL is the whole
            // definition — pi runs that one. Merging it onto the global entry
            // kept the global command line, so the detail pane described a
            // server nobody was running (and could show a stdio command next to
            // the project's URL).
            Some(index) if !entry.overridden => servers[index] = entry,
            Some(index) => {
                let base = &servers[index];
                servers[index] = McpServerEntry {
                    name: entry.name,
                    // No `enabled` in the project file means "inherit", not
                    // "on": a project entry that only tweaks `exposure` used to
                    // silently re-enable a server disabled globally.
                    enabled: if entry.enabled_explicit {
                        entry.enabled
                    } else {
                        base.enabled
                    },
                    exposure: entry.exposure.or_else(|| base.exposure.clone()),
                    scope: ResourceScope::Project,
                    source_path: project_path.clone(),
                    overridden: true,
                    ..base.clone()
                };
            }
            None => servers.push(entry),
        }
    }

    servers
}

/// Insert or update an MCP server in `<agentDir>/mcp.json`, preserving unknown keys.
pub fn upsert_mcp_server(server: &McpServerEntry) -> Result<()> {
    upsert_mcp_server_in(&resolve_agent_dir(), server)
}

/// Insert or update an MCP server in `<dir>/mcp.json`, preserving unknown keys.
pub fn upsert_mcp_server_in(agent_dir: &Path, server: &McpServerEntry) -> Result<()> {
    upsert_mcp_server_at(&agent_dir.join(MCP_FILE), server)
}

/// Insert or update an MCP server in one `mcp.json`, preserving unknown keys.
pub fn upsert_mcp_server_at(path: &Path, server: &McpServerEntry) -> Result<()> {
    let server_name = server.name.trim();
    if server_name.is_empty() {
        return Err(anyhow!("MCP server name cannot be empty"));
    }

    let mut root = read_json_object_or_empty(path, false)?;

    let servers_val = root
        .entry("mcpServers".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !servers_val.is_object() {
        *servers_val = Value::Object(Map::new());
    }
    let servers_map = servers_val
        .as_object_mut()
        .expect("mcpServers was just ensured to be an object");

    let mut entry = servers_map
        .get(server_name)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    match server.url.as_deref().map(str::trim) {
        Some(url) if !url.is_empty() => {
            entry.insert("url".to_string(), Value::String(url.to_string()));
        }
        _ => {
            entry.remove("url");
        }
    }

    match server.command.as_deref().map(str::trim) {
        Some(cmd) if !cmd.is_empty() => {
            entry.insert("command".to_string(), Value::String(cmd.to_string()));
        }
        _ => {
            entry.remove("command");
        }
    }

    if !server.args.is_empty() {
        entry.insert(
            "args".to_string(),
            Value::Array(server.args.iter().cloned().map(Value::String).collect()),
        );
    } else {
        entry.remove("args");
    }

    match server.description.as_deref().map(str::trim) {
        Some(desc) if !desc.is_empty() => {
            entry.insert("description".to_string(), Value::String(desc.to_string()));
        }
        _ => {
            entry.remove("description");
        }
    }

    // Matches Pi SDK semantics: `enabled: true` omits the key, `enabled: false` writes it.
    if server.enabled {
        entry.remove("enabled");
    } else {
        entry.insert("enabled".to_string(), Value::Bool(false));
    }

    servers_map.insert(server_name.to_string(), Value::Object(entry));
    write_json_object_atomic(path, &root, true)?;
    Ok(())
}

/// Enable or disable an existing MCP server in `<agentDir>/mcp.json`.
///
/// Returns `Ok(true)` if the server existed and was updated, `Ok(false)` if not found.
#[allow(dead_code)]
pub fn toggle_mcp_server(name: &str, enabled: bool) -> Result<bool> {
    toggle_mcp_server_in(&resolve_agent_dir(), name, enabled)
}

/// Enable or disable an existing MCP server in `<dir>/mcp.json`.
#[allow(dead_code)]
pub fn toggle_mcp_server_in(agent_dir: &Path, name: &str, enabled: bool) -> Result<bool> {
    set_mcp_server_enabled_at(&agent_dir.join(MCP_FILE), name, enabled)
}

/// Enable or disable an existing MCP server in one `mcp.json`, preserving all other keys.
pub fn set_mcp_server_enabled_at(path: &Path, name: &str, enabled: bool) -> Result<bool> {
    if !path.exists() {
        return Ok(false);
    }
    let mut root = read_json_object_or_empty(path, false)?;
    let Some(entry) = root
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .and_then(|servers| servers.get_mut(name))
        .and_then(Value::as_object_mut)
    else {
        return Ok(false);
    };

    if enabled {
        entry.remove("enabled");
    } else {
        entry.insert("enabled".to_string(), Value::Bool(false));
    }

    write_json_object_atomic(path, &root, true)?;
    Ok(true)
}

/// Delete an MCP server by name from `<agentDir>/mcp.json`.
///
/// Returns `Ok(true)` if the server existed and was removed, `Ok(false)` otherwise.
pub fn delete_mcp_server(name: &str) -> Result<bool> {
    delete_mcp_server_in(&resolve_agent_dir(), name)
}

/// Delete an MCP server by name from `<dir>/mcp.json`.
pub fn delete_mcp_server_in(agent_dir: &Path, name: &str) -> Result<bool> {
    delete_mcp_server_at(&agent_dir.join(MCP_FILE), name)
}

/// Delete an MCP server by name from one `mcp.json`, preserving all other keys.
pub fn delete_mcp_server_at(path: &Path, name: &str) -> Result<bool> {
    if !path.exists() {
        return Ok(false);
    }
    let mut root = read_json_object_or_empty(path, false)?;
    let removed = root
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        .and_then(|servers| servers.remove(name))
        .is_some();

    if removed {
        write_json_object_atomic(path, &root, true)?;
    }
    Ok(removed)
}

// ============================================================================
// Extension / Skill / Agent / NPM Discovery
// ============================================================================

/// Discover extensions, skills, agents, and npm packages from:
/// - `<agentDir>/{extensions,skills,agents,npm}`
/// - `<cwd>/.pi/{extensions,skills,npm}`
pub fn discover_extensions_and_skills(cwd: &Path) -> Vec<DiscoveredResource> {
    discover_extensions_and_skills_in(&resolve_agent_dir(), cwd)
}

/// Discover extensions, skills, agents, and npm packages using an explicit `agent_dir` and `cwd`.
pub fn discover_extensions_and_skills_in(agent_dir: &Path, cwd: &Path) -> Vec<DiscoveredResource> {
    let mut results = Vec::new();

    // Global resources under <agentDir>
    scan_extensions_dir(
        &agent_dir.join("extensions"),
        ResourceScope::Global,
        &mut results,
    );
    scan_skills_dir(
        &agent_dir.join("skills"),
        ResourceScope::Global,
        &mut results,
    );
    scan_agents_dir(
        &agent_dir.join("agents"),
        ResourceScope::Global,
        &mut results,
    );
    scan_npm_dir(&agent_dir.join("npm"), ResourceScope::Global, &mut results);

    // Project resources under <cwd>/.pi
    let project_pi = cwd.join(DEFAULT_CONFIG_DIR);
    scan_extensions_dir(
        &project_pi.join("extensions"),
        ResourceScope::Project,
        &mut results,
    );
    scan_skills_dir(
        &project_pi.join("skills"),
        ResourceScope::Project,
        &mut results,
    );
    // `pi install -l` puts the package under `<cwd>/.pi/npm`, not the agent dir
    // (`PackageManager.getNpmInstallRoot`: `scope === "project"` -> `cwd/.pi/npm`),
    // so a project install never appeared on the Plugins page.
    scan_npm_dir(
        &project_pi.join("npm"),
        ResourceScope::Project,
        &mut results,
    );

    results.sort_by(|a, b| {
        a.scope
            .cmp(&b.scope)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    results
}

fn scan_extensions_dir(dir: &Path, scope: ResourceScope, out: &mut Vec<DiscoveredResource>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if file_name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            let pkg_meta = read_package_json_meta(&path.join("package.json"));
            let has_index = path.join("index.ts").is_file()
                || path.join("index.js").is_file()
                || path.join("index.mjs").is_file()
                || pkg_meta.is_some();
            if has_index {
                let (name, description) = match pkg_meta {
                    Some((pkg_name, pkg_desc)) => (pkg_name.unwrap_or(file_name), pkg_desc),
                    None => (file_name, None),
                };
                out.push(DiscoveredResource {
                    name,
                    kind: DiscoveredResourceKind::Extension,
                    scope,
                    path,
                    description,
                    enabled: true,
                });
            }
        } else if path.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "ts" | "js" | "mjs" | "cjs") {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&file_name)
                    .to_string();
                out.push(DiscoveredResource {
                    name: stem,
                    kind: DiscoveredResourceKind::Extension,
                    scope,
                    path,
                    description: None,
                    enabled: true,
                });
            }
        }
    }
}

fn scan_skills_dir(dir: &Path, scope: ResourceScope, out: &mut Vec<DiscoveredResource>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if file_name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            let skill_md = path.join("SKILL.md");
            let skill_md_lower = path.join("skill.md");
            let target = if skill_md.is_file() {
                Some(skill_md)
            } else if skill_md_lower.is_file() {
                Some(skill_md_lower)
            } else {
                None
            };
            if let Some(md_path) = target {
                let fm = parse_markdown_frontmatter(&md_path);
                out.push(DiscoveredResource {
                    name: fm.name.unwrap_or(file_name),
                    kind: DiscoveredResourceKind::Skill,
                    scope,
                    path: md_path,
                    description: fm.description,
                    enabled: !fm.disable_model_invocation,
                });
            }
        } else if path.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "md" {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&file_name)
                    .to_string();
                let fm = parse_markdown_frontmatter(&path);
                out.push(DiscoveredResource {
                    name: fm.name.unwrap_or(stem),
                    kind: DiscoveredResourceKind::Skill,
                    scope,
                    path,
                    description: fm.description,
                    enabled: !fm.disable_model_invocation,
                });
            }
        }
    }
}

fn scan_agents_dir(dir: &Path, scope: ResourceScope, out: &mut Vec<DiscoveredResource>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if file_name.starts_with('.') {
            continue;
        }
        if path.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "md" | "json" | "yaml" | "yml") {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&file_name)
                    .to_string();
                let fm = if ext == "md" {
                    parse_markdown_frontmatter(&path)
                } else {
                    FrontmatterInfo::default()
                };
                out.push(DiscoveredResource {
                    name: fm.name.unwrap_or(stem),
                    kind: DiscoveredResourceKind::Agent,
                    scope,
                    path,
                    description: fm.description,
                    enabled: true,
                });
            }
        } else if path.is_dir() {
            let agent_md = path.join("AGENT.md");
            let fm = if agent_md.is_file() {
                parse_markdown_frontmatter(&agent_md)
            } else {
                FrontmatterInfo::default()
            };
            out.push(DiscoveredResource {
                name: fm.name.unwrap_or(file_name),
                kind: DiscoveredResourceKind::Agent,
                scope,
                path,
                description: fm.description,
                enabled: true,
            });
        }
    }
}

fn scan_npm_dir(dir: &Path, scope: ResourceScope, out: &mut Vec<DiscoveredResource>) {
    if !dir.is_dir() {
        return;
    }

    // Pi installs npm packages into `<agentDir>/npm/node_modules/...` (or direct subdirs).
    let node_modules = dir.join("node_modules");
    let scan_root = if node_modules.is_dir() {
        node_modules
    } else {
        dir.to_path_buf()
    };

    let Ok(entries) = fs::read_dir(&scan_root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if file_name.starts_with('.') || !path.is_dir() {
            continue;
        }
        if file_name.starts_with('@') {
            // Scoped npm packages: `@scope/<pkg>`
            let Ok(scoped_entries) = fs::read_dir(&path) else {
                continue;
            };
            for scoped in scoped_entries.flatten() {
                let pkg_path = scoped.path();
                if !pkg_path.is_dir() {
                    continue;
                }
                let pkg_dir_name = scoped.file_name().to_string_lossy().into_owned();
                let fallback_name = format!("{file_name}/{pkg_dir_name}");
                if let Some((pkg_name, pkg_desc)) =
                    read_package_json_meta(&pkg_path.join("package.json"))
                {
                    out.push(DiscoveredResource {
                        name: pkg_name.unwrap_or(fallback_name),
                        kind: DiscoveredResourceKind::NpmPackage,
                        scope,
                        path: pkg_path,
                        description: pkg_desc,
                        enabled: true,
                    });
                }
            }
        } else if let Some((pkg_name, pkg_desc)) =
            read_package_json_meta(&path.join("package.json"))
        {
            out.push(DiscoveredResource {
                name: pkg_name.unwrap_or(file_name),
                kind: DiscoveredResourceKind::NpmPackage,
                scope,
                path,
                description: pkg_desc,
                enabled: true,
            });
        }
    }
}

fn read_package_json_meta(path: &Path) -> Option<(Option<String>, Option<String>)> {
    let raw = fs::read_to_string(path).ok()?;
    let val: Value = serde_json::from_str(strip_bom(&raw)).ok()?;
    let obj = val.as_object()?;
    Some((
        read_non_empty_str(obj, "name"),
        read_non_empty_str(obj, "description"),
    ))
}

#[derive(Default)]
struct FrontmatterInfo {
    name: Option<String>,
    description: Option<String>,
    disable_model_invocation: bool,
}

fn parse_markdown_frontmatter(path: &Path) -> FrontmatterInfo {
    let Ok(raw) = fs::read_to_string(path) else {
        return FrontmatterInfo::default();
    };
    let text = strip_bom(&raw);
    let mut lines = text.lines();
    let Some(first) = lines.next() else {
        return FrontmatterInfo::default();
    };
    if first.trim() != "---" {
        return FrontmatterInfo::default();
    }

    let mut info = FrontmatterInfo::default();
    for line in lines {
        let trimmed = line.trim();
        if trimmed == "---" || trimmed == "..." {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let val = v.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            match key {
                "name" if !val.is_empty() => info.name = Some(val.to_string()),
                "description" if !val.is_empty() => info.description = Some(val.to_string()),
                "disable-model-invocation" => {
                    info.disable_model_invocation = val.eq_ignore_ascii_case("true");
                }
                _ => {}
            }
        }
    }
    info
}

// ============================================================================
// Installed packages (`settings.json` → `packages`) + plugin detail metadata
// ============================================================================

/// `<dir>/settings.json`
pub fn settings_file_in(dir: &Path) -> PathBuf {
    dir.join(SETTINGS_FILE)
}

/// `<cwd>/.pi/settings.json` — pi's project settings (where `-l` installs land).
pub fn project_settings_file(cwd: &Path) -> PathBuf {
    cwd.join(DEFAULT_CONFIG_DIR).join(SETTINGS_FILE)
}

/// Package specs listed in `<path>`'s `packages` array (`pi install` writes here).
pub fn load_installed_packages_at(path: &Path) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(strip_bom(&raw)) else {
        return Vec::new();
    };
    value
        .get("packages")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(package_entry_source)
                .map(str::trim)
                .filter(|spec| !spec.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The package source of one `packages[]` entry.
///
/// pi accepts both forms: a plain string, or `{"source": "...", "skills": [...]}`
/// when the user restricted which resources to load. Reading only the string form
/// reported such a package as not installed, so the Plugins row showed 已停用 and
/// "enable" appended a second, string-shaped record for the same package.
fn package_entry_source(value: &Value) -> Option<&str> {
    match value {
        Value::String(spec) => Some(spec),
        Value::Object(map) => map.get("source").and_then(Value::as_str),
        _ => None,
    }
}

/// Add or remove `spec` in `<path>`'s `packages` array.
///
/// Disabling a plugin is exactly «把 spec 从 packages 里拿掉，文件留在盘上»,
/// so the toggle and `pi remove` stay independent. Returns `Ok(false)` when the
/// file was already in the requested state.
pub fn set_package_listed_at(path: &Path, spec: &str, listed: bool) -> Result<bool> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Err(anyhow!("包名为空"));
    }
    let mut obj = read_json_object_or_empty(path, true)?;
    let mut packages = match obj.get("packages") {
        None => Vec::new(),
        // Entries can be objects (`{spec, source}`) as well as strings. Rewriting
        // the array as `Vec<String>` would drop every object entry, i.e. a toggle
        // of one package would silently uninstall the others.
        Some(Value::Array(arr)) => arr.clone(),
        Some(_) => return Ok(false),
    };
    let wanted = spec_identity(spec);
    let matches =
        |value: &Value| package_entry_source(value).is_some_and(|s| spec_identity(s) == wanted);
    let present = packages.iter().any(matches);
    if present == listed {
        return Ok(false);
    }
    if listed {
        packages.push(Value::String(spec.to_string()));
    } else {
        packages.retain(|value| !matches(value));
    }
    obj.insert("packages".to_string(), Value::Array(packages));
    write_json_object_atomic(path, &obj, false)?;
    Ok(true)
}

/// The part of a package spec that identifies the package, without `@version`.
///
/// `pi install` records exactly what the user typed, so the same package is
/// often listed twice — `npm:foo` and `npm:foo@1.2.0`. Comparing raw strings
/// made the toggle append a duplicate instead of flipping the existing one.
/// Local paths and scoped names are returned untouched: only a trailing
/// `@something` on a spec that is not a path can be a version.
/// The part of a package spec that identifies the package, ignoring a version
/// or tag. `pi` persists the spec verbatim, so `npm:foo@1.2.3` and `npm:foo`
/// are the same package and must compare equal wherever "is it installed?" is
/// asked — including in the UI.
pub(crate) fn spec_identity(spec: &str) -> &str {
    let spec = spec.trim();
    if spec.starts_with('.') || spec.starts_with('/') || spec.starts_with("file:") {
        return spec;
    }
    // Only a `@` after the last `/` can be a version. Taking the scoped-name
    // separator instead (`npm:@scope/pkg`) collapsed every scoped package to
    // `npm:`, so they all compared equal: removing one removed all of them, and
    // "enable" saw it as already installed and wrote nothing.
    let name_start = spec.rfind('/').map_or(0, |slash| slash + 1);
    match spec.rfind('@') {
        Some(at) if at > 0 && at >= name_start => &spec[..at],
        _ => spec,
    }
}

/// What the plugin detail pane shows beyond the discovered resource itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PluginDetail {
    /// `version` from the owning `package.json`.
    pub version: Option<String>,
    /// npm package name (`@scope/name`) when the resource came from a package.
    pub package: Option<String>,
    /// `(kind, path)` pairs resolved from the package manifest
    /// (`pi.extensions` / `pi.skills` / `pi.prompts` / `pi.agents` / `pi.themes`).
    pub resolved: Vec<(String, String)>,
    /// The package declares a `pi` manifest (or a known resource dir), i.e. it is a
    /// real pi package rather than a transitive npm dependency.
    pub from_manifest: bool,
}

const MANIFEST_KEYS: [(&str, &str); 5] = [
    ("extensions", "扩展"),
    ("skills", "技能"),
    ("prompts", "提示词"),
    ("agents", "Agent"),
    ("themes", "主题"),
];

/// Push one manifest entry. Directories are expanded one level so `pi.skills: ["./skills"]`
/// counts (and lists) the individual skills/prompts instead of a single opaque path.
fn push_manifest_entry(detail: &mut PluginDetail, pkg_root: &Path, label: &str, rel: &str) {
    const MAX_ENTRIES: usize = 40;
    let abs = pkg_root.join(rel);
    if abs.is_dir() {
        if let Ok(entries) = fs::read_dir(&abs) {
            let mut names: Vec<String> = entries
                .flatten()
                .filter(|entry| entry.path().is_dir() || is_resource_file(&entry.path()))
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            let total = names.len();
            names.truncate(MAX_ENTRIES);
            if !names.is_empty() {
                for name in names {
                    detail.resolved.push((
                        label.to_string(),
                        format!("{}/{name}", rel.trim_end_matches('/')),
                    ));
                }
                // The cap keeps the detail pane from becoming a wall of paths,
                // but a silent cut reads as "this is everything". Say so with a
                // label no counter looks at.
                if total > MAX_ENTRIES {
                    detail.resolved.push((
                        "提示".to_string(),
                        format!("{rel} 里还有 {} 项未列出", total - MAX_ENTRIES),
                    ));
                }
                return;
            }
        }
    }
    detail.resolved.push((label.to_string(), rel.to_string()));
}

/// Read `version` / `pi` manifest for one discovered resource.
pub fn plugin_detail(resource: &DiscoveredResource) -> PluginDetail {
    let mut detail = PluginDetail::default();

    let manifest_path = if resource.kind == DiscoveredResourceKind::NpmPackage {
        Some(resource.path.join("package.json"))
    } else {
        // A file extension/skill/agent may still live inside an npm package.
        resource
            .path
            .ancestors()
            .skip(1)
            .take(4)
            .map(|dir| dir.join("package.json"))
            .find(|candidate| candidate.is_file())
    };

    if let Some(manifest_path) = manifest_path {
        // Root used to expand relative manifest paths (`pi.extensions: ["./x.ts"]`).
        let pkg_root = manifest_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| resource.path.clone());
        if let Ok(raw) = fs::read_to_string(&manifest_path) {
            if let Ok(value) = serde_json::from_str::<Value>(strip_bom(&raw)) {
                if let Some(obj) = value.as_object() {
                    detail.version = read_non_empty_str(obj, "version");
                    detail.package = if resource.kind == DiscoveredResourceKind::NpmPackage {
                        read_non_empty_str(obj, "name")
                    } else {
                        None
                    };
                    if let Some(pi_obj) = obj.get("pi").and_then(Value::as_object) {
                        detail.from_manifest = true;
                        for (key, label) in MANIFEST_KEYS {
                            let Some(entries) = pi_obj.get(key).and_then(Value::as_array) else {
                                continue;
                            };
                            for entry in entries {
                                let rel = entry.as_str().map(str::to_string).or_else(|| {
                                    entry
                                        .get("path")
                                        .and_then(Value::as_str)
                                        .map(str::to_string)
                                });
                                if let Some(rel) = rel {
                                    push_manifest_entry(&mut detail, &pkg_root, label, &rel);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    if resource.kind == DiscoveredResourceKind::NpmPackage && detail.resolved.is_empty() {
        // No `pi` manifest: fall back to well-known subdirectories.
        for (dir_name, label) in [
            ("extensions", "扩展"),
            ("skills", "技能"),
            ("prompts", "提示词"),
            ("themes", "主题"),
            ("agents", "Agent"),
        ] {
            let dir = resource.path.join(dir_name);
            if !dir.is_dir() {
                continue;
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut names: Vec<String> = entries
                .flatten()
                .filter(|entry| entry.path().is_dir() || is_resource_file(&entry.path()))
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            for name in names {
                detail
                    .resolved
                    .push((label.to_string(), format!("{dir_name}/{name}")));
            }
            if !detail.resolved.is_empty() {
                detail.from_manifest = true;
            }
        }
    }

    if detail.resolved.is_empty() {
        let label = match resource.kind {
            DiscoveredResourceKind::Extension => "扩展",
            DiscoveredResourceKind::Skill => "技能",
            DiscoveredResourceKind::Agent => "Agent",
            DiscoveredResourceKind::NpmPackage => "包",
        };
        detail.resolved.push((
            label.to_string(),
            resource
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| resource.path.to_string_lossy().into_owned()),
        ));
    }

    detail
}

fn is_resource_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("ts" | "js" | "mjs" | "cjs" | "md" | "json")
    )
}

// ============================================================================
// Endpoint Reachability Check
// ============================================================================

/// Test TCP reachability of a base URL (e.g. `https://api.openai.com/v1` or `http://127.0.0.1:11434/v1`)
/// with a 3-second timeout using `std::net::TcpStream::connect_timeout` inside `tokio::task::spawn_blocking`.
///
/// Returns `Ok(latency_ms)` on success or `Err(reason)` on failure/timeout.
pub async fn test_endpoint_reachability(base_url: &str) -> Result<u128, String> {
    use std::net::{TcpStream, ToSocketAddrs};

    let addr = parse_host_port(base_url)?;
    let addr_for_err = addr.clone();
    let timeout_dur = Duration::from_secs(3);

    let join_fut = tokio::task::spawn_blocking(move || -> Result<u128, String> {
        let start = Instant::now();
        let mut addrs = addr
            .to_socket_addrs()
            .map_err(|err| format!("DNS resolution failed ({addr}): {err}"))?;
        let Some(first) = addrs.next() else {
            return Err(format!("No socket addresses resolved for {addr}"));
        };

        let mut last_err = None;
        for sock_addr in std::iter::once(first).chain(addrs) {
            let remaining = timeout_dur.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return Err(format!("Connection timed out after 3s ({addr})"));
            }
            match TcpStream::connect_timeout(&sock_addr, remaining) {
                Ok(_stream) => return Ok(start.elapsed().as_millis()),
                Err(err) => last_err = Some(err),
            }
        }

        let err = last_err
            .map(|e| e.to_string())
            .unwrap_or_else(|| "unknown error".to_string());
        Err(format!("Connection failed ({addr}): {err}"))
    });

    match tokio::time::timeout(timeout_dur, join_fut).await {
        Ok(Ok(res)) => res,
        Ok(Err(join_err)) => Err(format!(
            "Reachability task failed ({addr_for_err}): {join_err}"
        )),
        Err(_) => Err(format!("Connection timed out after 3s ({addr_for_err})")),
    }
}

fn parse_host_port(base_url: &str) -> Result<String, String> {
    let trimmed = base_url.trim();
    if trimmed.is_empty() {
        return Err("Base URL is empty".to_string());
    }

    // Schemes are case-insensitive (RFC 3986), so `HTTPS://…` is a valid base
    // URL. Comparing the prefix case-sensitively reported it as unsupported.
    let lower = trimmed.to_ascii_lowercase();
    let (default_port, rest) = if lower.starts_with("https://") {
        (443u16, &trimmed["https://".len()..])
    } else if lower.starts_with("http://") {
        (80u16, &trimmed["http://".len()..])
    } else if trimmed.contains("://") {
        return Err(format!("Unsupported URL scheme in \"{trimmed}\""));
    } else {
        (443u16, trimmed)
    };

    // Strip path, query, fragment
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("").trim();

    // Strip optional userinfo (`user:pass@host`)
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or(authority);

    if host_port.is_empty() {
        return Err(format!("Missing host in URL \"{trimmed}\""));
    }

    // Handle bracketed IPv6: `[::1]:8080` or `[::1]`
    if let Some(after_bracket) = host_port.strip_prefix('[') {
        let Some((ipv6, tail)) = after_bracket.split_once(']') else {
            return Err(format!("Invalid IPv6 address in \"{trimmed}\""));
        };
        if ipv6.is_empty() {
            return Err(format!("Empty IPv6 host in \"{trimmed}\""));
        }
        if tail.is_empty() {
            return Ok(format!("[{ipv6}]:{default_port}"));
        }
        if let Some(port_str) = tail.strip_prefix(':') {
            let port: u16 = port_str
                .parse()
                .map_err(|_| format!("Invalid port \"{port_str}\" in \"{trimmed}\""))?;
            return Ok(format!("[{ipv6}]:{port}"));
        }
        return Err(format!("Invalid authority in \"{trimmed}\""));
    }

    // IPv4 or hostname with optional `:port`
    if let Some((host, port_str)) = host_port.rsplit_once(':') {
        if host.is_empty() {
            return Err(format!("Missing host in URL \"{trimmed}\""));
        }
        let port: u16 = port_str
            .parse()
            .map_err(|_| format!("Invalid port \"{port_str}\" in \"{trimmed}\""))?;
        Ok(format!("{host}:{port}"))
    } else {
        Ok(format!("{host_port}:{default_port}"))
    }
}

// ============================================================================
// JSON / Atomic File Helpers
// ============================================================================

fn read_non_empty_str(obj: &Map<String, Value>, key: &str) -> Option<String> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

fn read_json_object_or_empty(path: &Path, allow_jsonc: bool) -> Result<Map<String, Value>> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let raw =
        fs::read_to_string(path).with_context(|| format!("Failed to read {}", path.display()))?;
    let stripped = strip_bom(&raw);
    if stripped.trim().is_empty() {
        return Ok(Map::new());
    }
    let parsed: Value = if allow_jsonc {
        let cleaned = strip_jsonc_comments_and_trailing_commas(stripped);
        serde_json::from_str(&cleaned)
            .with_context(|| format!("Failed to parse JSON in {}", path.display()))?
    } else {
        serde_json::from_str(stripped)
            .with_context(|| format!("Failed to parse JSON in {}", path.display()))?
    };

    parsed
        .as_object()
        .cloned()
        .ok_or_else(|| anyhow!("Expected a top-level JSON object in {}", path.display()))
}

fn write_json_object_atomic(path: &Path, obj: &Map<String, Value>, private: bool) -> Result<()> {
    // Follow symlinks so dotfiles symlinks are updated at their target instead of replaced.
    let target_path = if path
        .symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        fs::canonicalize(path)
            .with_context(|| format!("Failed to resolve symlink {}", path.display()))?
    } else {
        path.to_path_buf()
    };

    let parent = target_path.parent().ok_or_else(|| {
        anyhow!(
            "Target path has no parent directory: {}",
            target_path.display()
        )
    })?;
    if !parent.exists() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create directory {}", parent.display()))?;
    }

    let mut content = serde_json::to_string_pretty(&Value::Object(obj.clone()))
        .context("Failed to serialize JSON object")?;
    content.push('\n');

    let file_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.json");
    let tmp_name = format!(".{file_name}.{}.tmp", uuid::Uuid::new_v4());
    let tmp_path = parent.join(tmp_name);

    let write_res = (|| -> Result<()> {
        let mut file = open_temp_file(&tmp_path, private)?;
        file.write_all(content.as_bytes())
            .with_context(|| format!("Failed to write temp file {}", tmp_path.display()))?;
        file.sync_all()
            .with_context(|| format!("Failed to sync temp file {}", tmp_path.display()))?;
        drop(file);
        fs::rename(&tmp_path, &target_path).with_context(|| {
            format!(
                "Failed to replace {} with {}",
                target_path.display(),
                tmp_path.display()
            )
        })?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

fn open_temp_file(path: &Path, private: bool) -> Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(if private { 0o600 } else { 0o644 });
    }
    #[cfg(not(unix))]
    let _ = private;

    opts.open(path)
        .with_context(|| format!("Failed to create temp file {}", path.display()))
}

/// Strip `//` line comments, `/* ... */` block comments, and trailing commas outside string literals.
fn strip_jsonc_comments_and_trailing_commas(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut no_comments = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escape = false;

    while i < chars.len() {
        let c = chars[i];
        if in_string {
            no_comments.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }

        if c == '"' {
            in_string = true;
            no_comments.push(c);
            i += 1;
        } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
        } else {
            no_comments.push(c);
            i += 1;
        }
    }

    // Remove trailing commas before `}` or `]` outside strings.
    let chars: Vec<char> = no_comments.chars().collect();
    let mut out = String::with_capacity(no_comments.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escape = false;

    while i < chars.len() {
        let c = chars[i];
        if in_string {
            out.push(c);
            if escape {
                escape = false;
            } else if c == '\\' {
                escape = true;
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }

        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
        } else if c == ',' {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_whitespace() {
                j += 1;
            }
            if j < chars.len() && matches!(chars[j], '}' | ']') {
                // Skip trailing comma
                i += 1;
            } else {
                out.push(c);
                i += 1;
            }
        } else {
            out.push(c);
            i += 1;
        }
    }

    out
}

/// `<cwd>/.pi` 里哪些东西要「项目受信任」才加载（pi 自己的清单）。
const TRUST_REQUIRING_PROJECT_ENTRIES: [&str; 7] = [
    "settings.json",
    "mcp.json",
    "extensions",
    "skills",
    "prompts",
    "themes",
    "SYSTEM.md",
];

/// 项目路径比较：`trust.json` 里的键是 pi 自己写下的绝对路径，大小写和分隔符
/// 都可能与调用方手里的那串不同（Windows 上同一目录能存成两种大小写，且
/// `canonicalize` 可能带 `\\?\` 前缀）。
fn same_project_path(a: &str, b: &str) -> bool {
    normalize_project_path(a) == normalize_project_path(b)
}

/// 统一分隔符、去掉 `canonicalize` 的 `\\?\` / `\\?\UNC\` 前缀，再按平台决定
/// 要不要折叠大小写。
///
/// 前缀必须在统一分隔符之后才认：调用方可能给 `//?/C:/x`，也可能给
/// `\\?\C:\x`，而它们是同一个目录。
pub(crate) fn normalize_project_path(raw: &str) -> String {
    let unified = raw.trim().replace('/', "\\");
    let verbatim_unc = "\\\\?\\UNC\\";
    let verbatim = "\\\\?\\";
    let unprefixed = if let Some(rest) = unified.strip_prefix(verbatim_unc) {
        format!("\\\\{rest}")
    } else if let Some(rest) = unified.strip_prefix(verbatim) {
        rest.to_string()
    } else {
        unified
    };
    let stripped = unprefixed.trim_end_matches('\\');
    if cfg!(windows) {
        stripped.to_ascii_lowercase()
    } else {
        stripped.to_string()
    }
}

/// `<cwd>/.pi` 里有没有需要授权才生效的东西。
pub fn project_has_local_resources(cwd: &Path) -> bool {
    let pi_dir = cwd.join(".pi");
    TRUST_REQUIRING_PROJECT_ENTRIES
        .iter()
        .any(|entry| pi_dir.join(entry).exists())
}

/// pi 对 `cwd` 的授权结论：`Some(true)`/`Some(false)` 来自已保存的决定，
/// `None` 表示没存过（pi 在无 UI 的 rpc 模式里把这当成「不信任」）。
///
/// 最近的祖先目录生效，`null` 不算决定（pi 的 `trust.json` 用 `null` 表示
/// 「这一层不表态」）。
pub fn project_trust_decision(agent_dir: &Path, cwd: &Path) -> Option<bool> {
    let raw = fs::read_to_string(agent_dir.join(TRUST_FILE)).ok()?;
    let saved: Value = serde_json::from_str(&raw).ok()?;
    let map = saved.as_object()?;
    let mut current = Some(cwd.to_path_buf());
    while let Some(dir) = current {
        let dir_label = dir.to_string_lossy().to_string();
        if let Some((_, value)) = map
            .iter()
            .find(|(key, _)| same_project_path(key, &dir_label))
        {
            if let Some(decided) = value.as_bool() {
                return Some(decided);
            }
        }
        current = dir.parent().map(Path::to_path_buf);
    }
    None
}

/// 写下授权结论，形状与 pi 自己存的一致（`{<绝对路径>: true}`），不认识的键原样留着。
pub fn set_project_trust(agent_dir: &Path, cwd: &Path, trusted: bool) -> Result<(), String> {
    let path = agent_dir.join(TRUST_FILE);
    let mut map: Map<String, Value> = match fs::read_to_string(&path) {
        Ok(raw) => match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Object(map)) => map,
            // 读不懂的文件不就地覆盖（与 desktop-ui.json 同一条规矩）。
            Ok(_) => return Err(format!("{} 不是 JSON 对象，没有改写", path.display())),
            Err(err) => return Err(format!("{} 读不懂（{err}），没有改写", path.display())),
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Map::new(),
        Err(err) => return Err(format!("{} 读不到：{err}", path.display())),
    };
    let target = cwd.to_string_lossy().to_string();
    // 旧键可能是另一种写法（分隔符/大小写），留着会和新的这条打架。
    let stale: Vec<String> = map
        .keys()
        .filter(|key| same_project_path(key, &target))
        .cloned()
        .collect();
    for key in stale {
        map.remove(&key);
    }
    map.insert(target, Value::Bool(trusted));
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("建不了 {}：{err}", parent.display()))?;
    }
    let body = serde_json::to_string_pretty(&Value::Object(map))
        .map_err(|err| format!("序列化失败：{err}"))?;
    fs::write(
        &path,
        format!(
            "{body}
"
        ),
    )
    .map_err(|err| format!("写不进 {}：{err}", path.display()))
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "rift-agent-config-test-{prefix}-{}",
                uuid::Uuid::new_v4()
            ));
            fs::create_dir_all(&path).expect("create temp test dir");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn settings_round_trip_preserves_unknown_fields() {
        let dir = TempDir::new("settings");
        let settings_path = dir.path().join(SETTINGS_FILE);
        fs::write(
            &settings_path,
            r#"{
  "$schema": "https://pi.dev/schemas/settings.schema.json",
  "defaultProvider": "anthropic",
  "defaultModel": "claude-sonnet-4-5",
  "defaultThinkingLevel": "medium",
  "httpProxy": "http://127.0.0.1:7890",
  "customUnknownFlag": true,
  "compaction": { "enabled": true, "reserveTokens": 8192 }
}"#,
        )
        .unwrap();

        let loaded = load_pi_settings_in(dir.path()).unwrap();
        assert_eq!(loaded.default_provider.as_deref(), Some("anthropic"));
        assert_eq!(loaded.default_model.as_deref(), Some("claude-sonnet-4-5"));
        assert_eq!(loaded.default_thinking_level.as_deref(), Some("medium"));
        assert_eq!(loaded.http_proxy.as_deref(), Some("http://127.0.0.1:7890"));

        let updated = save_pi_settings_patch_in(
            dir.path(),
            &PiSettingsPatch {
                default_model: Some(Some("claude-opus-4-6".to_string())),
                http_proxy: Some(None),
                ..Default::default()
            },
        )
        .unwrap();

        assert_eq!(updated.default_provider.as_deref(), Some("anthropic"));
        assert_eq!(updated.default_model.as_deref(), Some("claude-opus-4-6"));
        assert_eq!(updated.default_thinking_level.as_deref(), Some("medium"));
        assert_eq!(updated.http_proxy, None);

        let raw: Value =
            serde_json::from_str(&fs::read_to_string(&settings_path).unwrap()).unwrap();
        assert_eq!(raw["customUnknownFlag"], Value::Bool(true));
        assert_eq!(raw["compaction"]["reserveTokens"], Value::from(8192));
        assert_eq!(
            raw["$schema"],
            Value::String("https://pi.dev/schemas/settings.schema.json".to_string())
        );
        assert!(raw.get("httpProxy").is_none());
    }

    #[test]
    fn auth_statuses_and_save_preserve_oauth_and_other_entries() {
        let dir = TempDir::new("auth");
        let auth_path = dir.path().join(AUTH_FILE);
        fs::write(
            &auth_path,
            r#"{
  "anthropic": {
    "type": "oauth",
    "access": "tok-access-test",
    "refresh": "tok-refresh-test",
    "expires": 1893456000000
  },
  "openai": {
    "type": "api_key",
    "key": "sk-test-existing",
    "env": { "OPENAI_ORG_ID": "org-123" }
  }
}"#,
        )
        .unwrap();

        let statuses = load_auth_statuses_in(dir.path()).unwrap();
        assert_eq!(statuses.len(), 2);
        assert_eq!(statuses["anthropic"].auth_type, "oauth");
        assert!(statuses["anthropic"].has_key);
        assert_eq!(statuses["openai"].auth_type, "api_key");
        assert!(statuses["openai"].has_key);

        // Update openai key and add google key
        save_provider_api_key_in(dir.path(), "openai", "sk-test-updated").unwrap();
        save_provider_api_key_in(dir.path(), "google", "AIza-test-key").unwrap();

        let raw: Value = serde_json::from_str(&fs::read_to_string(&auth_path).unwrap()).unwrap();
        // OAuth entry completely preserved
        assert_eq!(raw["anthropic"]["type"], "oauth");
        assert_eq!(raw["anthropic"]["access"], "tok-access-test");
        assert_eq!(raw["anthropic"]["refresh"], "tok-refresh-test");
        assert_eq!(raw["anthropic"]["expires"], 1893456000000i64);
        // Existing api_key env preserved
        assert_eq!(raw["openai"]["key"], "sk-test-updated");
        assert_eq!(raw["openai"]["env"]["OPENAI_ORG_ID"], "org-123");
        // New entry added
        assert_eq!(raw["google"]["type"], "api_key");
        assert_eq!(raw["google"]["key"], "AIza-test-key");

        // Clearing google removes it, but clearing oauth provider does not wipe oauth
        save_provider_api_key_in(dir.path(), "google", "").unwrap();
        save_provider_api_key_in(dir.path(), "anthropic", "").unwrap();
        let raw_after: Value =
            serde_json::from_str(&fs::read_to_string(&auth_path).unwrap()).unwrap();
        assert!(raw_after.get("google").is_none());
        assert_eq!(raw_after["anthropic"]["type"], "oauth");
    }

    #[test]
    fn custom_providers_round_trip_preserves_unknown_keys_and_redacts_key() {
        let dir = TempDir::new("models");
        let models_path = dir.path().join(MODELS_FILE);
        fs::write(
            &models_path,
            r#"{
  // Comment supported by Pi models.json
  "$schema": "https://pi.dev/schemas/models.schema.json",
  "extraRoot": "keep-me",
  "providers": {
    "deepseek": {
      "baseUrl": "https://api.deepseek.com/v1",
      "apiKey": "ds-secret-test",
      "api": "openai-completions",
      "authHeader": true,
      "headers": { "X-Custom": "1" },
      "models": [
        {
          "id": "deepseek-reasoner",
          "name": "DeepSeek R1",
          "reasoning": true,
          "contextWindow": 131072,
          "maxTokens": 16384
        }
      ]
    },
  }
}"#,
        )
        .unwrap();

        let providers = load_custom_providers_in(dir.path()).unwrap();
        assert_eq!(providers.len(), 1);
        let ds = &providers[0];
        assert_eq!(ds.name, "deepseek");
        assert_eq!(ds.base_url.as_deref(), Some("https://api.deepseek.com/v1"));
        assert!(ds.has_api_key);
        assert!(ds.api_key.is_none()); // never exposed on load
        assert_eq!(ds.models.len(), 1);
        assert_eq!(ds.models[0].id, "deepseek-reasoner");
        assert!(ds.models[0].reasoning);
        assert_eq!(ds.models[0].context_window, Some(131072));

        // Update deepseek without specifying api_key -> must preserve stored apiKey and unknown keys
        let mut edited = ds.clone();
        edited.models.push(CustomModelConfig {
            id: "deepseek-chat".to_string(),
            name: Some("DeepSeek V3".to_string()),
            reasoning: false,
            context_window: Some(65536),
        });
        upsert_custom_provider_in(dir.path(), &edited).unwrap();

        let raw: Value = serde_json::from_str(&fs::read_to_string(&models_path).unwrap()).unwrap();
        assert_eq!(raw["extraRoot"], "keep-me");
        assert_eq!(raw["providers"]["deepseek"]["apiKey"], "ds-secret-test");
        assert_eq!(raw["providers"]["deepseek"]["authHeader"], true);
        assert_eq!(raw["providers"]["deepseek"]["headers"]["X-Custom"], "1");
        assert_eq!(
            raw["providers"]["deepseek"]["models"][0]["maxTokens"],
            16384
        );
        assert_eq!(
            raw["providers"]["deepseek"]["models"][1]["id"],
            "deepseek-chat"
        );

        // Debug output must never leak api_key
        let with_secret = CustomProviderConfig {
            api_key: Some("super-secret-value".to_string()),
            ..edited
        };
        let debug_str = format!("{with_secret:?}");
        assert!(!debug_str.contains("super-secret-value"));
        assert!(debug_str.contains("[REDACTED]"));

        // Delete provider
        assert!(delete_custom_provider_in(dir.path(), "deepseek").unwrap());
        assert!(!delete_custom_provider_in(dir.path(), "deepseek").unwrap());
        let raw_after: Value =
            serde_json::from_str(&fs::read_to_string(&models_path).unwrap()).unwrap();
        assert_eq!(raw_after["extraRoot"], "keep-me");
        assert!(raw_after["providers"].get("deepseek").is_none());
    }

    #[test]
    fn mcp_servers_crud_and_toggle_preserves_unknown_keys() {
        let dir = TempDir::new("mcp");
        let mcp_path = dir.path().join(MCP_FILE);
        fs::write(
            &mcp_path,
            r#"{
  "autoEnableCodemode": true,
  "mcpServers": {
    "fs": {
      "command": "npx",
      "args": ["-y", "@modelcontextprotocol/server-filesystem", "."],
      "env": { "NODE_ENV": "production" },
      "exposure": "direct"
    }
  }
}"#,
        )
        .unwrap();

        let servers = load_mcp_servers_in(dir.path()).unwrap();
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].name, "fs");
        assert!(servers[0].enabled);
        assert_eq!(servers[0].command.as_deref(), Some("npx"));
        assert_eq!(servers[0].env_keys, vec!["NODE_ENV".to_string()]);
        assert_eq!(servers[0].exposure_label(), "direct");
        assert_eq!(servers[0].transport(), "stdio");
        assert_eq!(servers[0].scope, ResourceScope::Global);
        assert!(!servers[0].overridden);

        // Toggle off
        assert!(toggle_mcp_server_in(dir.path(), "fs", false).unwrap());
        let servers = load_mcp_servers_in(dir.path()).unwrap();
        assert!(!servers[0].enabled);

        // Toggle back on (deletes `enabled` key per Pi SDK convention)
        assert!(toggle_mcp_server_in(dir.path(), "fs", true).unwrap());
        let raw: Value = serde_json::from_str(&fs::read_to_string(&mcp_path).unwrap()).unwrap();
        assert_eq!(raw["autoEnableCodemode"], true);
        assert_eq!(raw["mcpServers"]["fs"]["env"]["NODE_ENV"], "production");
        assert_eq!(raw["mcpServers"]["fs"]["exposure"], "direct");
        assert!(raw["mcpServers"]["fs"].get("enabled").is_none());

        // Upsert new HTTP server
        upsert_mcp_server_in(
            dir.path(),
            &McpServerEntry {
                name: "remote".to_string(),
                url: Some("https://mcp.example.com/sse".to_string()),
                description: Some("Remote MCP".to_string()),
                ..Default::default()
            },
        )
        .unwrap();

        let servers = load_mcp_servers_in(dir.path()).unwrap();
        assert_eq!(servers.len(), 2);

        // Delete remote server
        assert!(delete_mcp_server_in(dir.path(), "remote").unwrap());
        assert!(!delete_mcp_server_in(dir.path(), "nonexistent").unwrap());
        let servers = load_mcp_servers_in(dir.path()).unwrap();
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].name, "fs");
    }

    #[test]
    fn mcp_scoped_loading_merges_project_overrides() {
        let agent_dir = TempDir::new("mcp-scoped-agent");
        let cwd_dir = TempDir::new("mcp-scoped-cwd");
        fs::write(
            agent_dir.path().join(MCP_FILE),
            r#"{
  "mcpServers": {
    "re": { "command": "re-mcp", "args": ["serve"], "env": { "B": "2", "A": "1" } },
    "docs": { "url": "https://mcp.example.com/sse" }
  }
}"#,
        )
        .unwrap();
        let project_dir = cwd_dir.path().join(DEFAULT_CONFIG_DIR);
        fs::create_dir_all(&project_dir).unwrap();
        fs::write(
            project_dir.join(MCP_FILE),
            r#"{
  "mcpServers": {
    "re": { "enabled": false, "exposure": "direct" },
    "local": { "command": "local-mcp" }
  }
}"#,
        )
        .unwrap();

        let servers = load_mcp_servers_scoped_in(agent_dir.path(), cwd_dir.path());
        assert_eq!(servers.len(), 3);

        let re = servers.iter().find(|s| s.name == "re").unwrap();
        // The override keeps the global command but takes the project's enabled/exposure.
        assert_eq!(re.command.as_deref(), Some("re-mcp"));
        assert_eq!(re.env_keys, vec!["A".to_string(), "B".to_string()]);
        assert!(!re.enabled);
        assert_eq!(re.exposure_label(), "direct");
        assert!(re.overridden);
        assert_eq!(re.scope, ResourceScope::Project);

        let docs = servers.iter().find(|s| s.name == "docs").unwrap();
        assert_eq!(docs.transport(), "http");
        assert!(!docs.overridden);

        let local = servers.iter().find(|s| s.name == "local").unwrap();
        assert_eq!(local.scope, ResourceScope::Project);
        assert!(!local.overridden);
        assert_eq!(local.command_line().as_deref(), Some("local-mcp"));
    }

    #[test]
    fn a_project_entry_that_names_a_command_replaces_the_global_one() {
        let agent_dir = TempDir::new("mcp-replace-agent");
        let cwd_dir = TempDir::new("mcp-replace-cwd");
        fs::write(
            agent_dir.path().join(MCP_FILE),
            r#"{"mcpServers": {"fs": {"command": "global-fs", "args": ["--global"]}}}"#,
        )
        .unwrap();
        let project_dir = cwd_dir.path().join(DEFAULT_CONFIG_DIR);
        fs::create_dir_all(&project_dir).unwrap();
        fs::write(
            project_dir.join(MCP_FILE),
            r#"{"mcpServers": {"fs": {"command": "local-fs", "args": ["--project"]}}}"#,
        )
        .unwrap();

        let servers = load_mcp_servers_scoped_in(agent_dir.path(), cwd_dir.path());
        assert_eq!(servers.len(), 1);
        let fs = &servers[0];
        // pi spawns the project's command; showing the global one described a
        // server that is not running.
        assert_eq!(fs.command_line().as_deref(), Some("local-fs --project"));
        assert_eq!(fs.scope, ResourceScope::Project);
        assert!(!fs.overridden);
    }

    #[test]
    fn a_project_entry_that_only_sets_exposure_inherits_the_global_enabled() {
        let agent_dir = TempDir::new("mcp-inherit-agent");
        let cwd_dir = TempDir::new("mcp-inherit-cwd");
        fs::write(
            agent_dir.path().join(MCP_FILE),
            r#"{"mcpServers": {"fs": {"command": "fs-mcp", "enabled": false}}}"#,
        )
        .unwrap();
        let project_dir = cwd_dir.path().join(DEFAULT_CONFIG_DIR);
        fs::create_dir_all(&project_dir).unwrap();
        fs::write(
            project_dir.join(MCP_FILE),
            r#"{"mcpServers": {"fs": {"exposure": "direct"}}}"#,
        )
        .unwrap();

        let servers = load_mcp_servers_scoped_in(agent_dir.path(), cwd_dir.path());
        let fs = servers.iter().find(|s| s.name == "fs").unwrap();
        // Absent `enabled` in the project file means "inherit", not "on".
        assert!(!fs.enabled);
        assert_eq!(fs.exposure_label(), "direct");
        assert_eq!(fs.command.as_deref(), Some("fs-mcp"));
    }

    #[test]
    fn an_unreadable_ui_prefs_file_is_set_aside_not_overwritten() {
        let dir = TempDir::new("ui-prefs");
        let path = dir.path().join(DESKTOP_UI_FILE);
        fs::write(&path, r#"{"darkMode": true, "riftEnabled""#).unwrap();

        let (prefs, bad) = load_ui_prefs_checked(&path);
        assert_eq!(prefs, UiPreferences::default());
        let bad = bad.expect("the damaged file must be kept somewhere");
        assert!(bad.is_file(), "{}", bad.display());
        assert!(
            !path.exists(),
            "the damaged file must not be left to be overwritten"
        );
        // The defaults we fell back to now have a clean path to be written to.
        save_ui_prefs_to(&path, &prefs).unwrap();
        assert_eq!(load_ui_prefs_from(&path), prefs);
    }

    #[test]
    fn a_saved_trust_decision_applies_to_the_nearest_parent() {
        let dir = TempDir::new("trust");
        let agent = dir.path().join("agent");
        fs::create_dir_all(&agent).unwrap();
        let project = dir.path().join("work");
        let nested = project.join("src").join("deep");
        fs::create_dir_all(&nested).unwrap();
        // pi writes the key with whatever separators the CLI saw; ours must match.
        fs::write(
            agent.join(TRUST_FILE),
            format!(
                r#"{{"{}": true}}"#,
                project.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();

        assert_eq!(project_trust_decision(&agent, &project), Some(true));
        assert_eq!(project_trust_decision(&agent, &nested), Some(true));
        // A sibling that never got a decision is not covered by the parent's.
        let other = dir.path().join("other");
        fs::create_dir_all(&other).unwrap();
        assert_eq!(project_trust_decision(&agent, &other), None);
    }

    #[test]
    fn a_verbatim_path_is_the_same_project() {
        // `canonicalize` can hand us `\\?\C:\Work\App` while pi stored the
        // plain path; treating them as two projects makes a trusted folder ask
        // to be trusted again.
        assert!(same_project_path(r"\\?\C:\Work\App", r"C:\Work\App"));
        assert!(same_project_path("C:/Work/App/", r"C:\Work\App"));
        assert!(same_project_path("//?/C:/Work/App", r"C:\Work\App"));
        // A canonicalized share becomes `\\?\UNC\srv\share`,
        // while pi stored the plain spelling of the same folder.
        assert!(same_project_path(
            r"\\?\UNC\srv\share\proj",
            r"\\srv\share\proj"
        ));
        assert!(!same_project_path(r"C:\Work\App", r"C:\Work\Other"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_are_compared_without_case() {
        // The same folder reaches us as `C:\Work` from one API and `c:\work`
        // from another; only Windows folds case.
        assert!(same_project_path(r"C:\Work\App", r"c:\work\app"));
    }

    #[test]
    fn a_null_trust_entry_is_not_a_decision() {
        let dir = TempDir::new("trust");
        let agent = dir.path().join("agent");
        fs::create_dir_all(&agent).unwrap();
        let project = dir.path().join("work");
        let nested = project.join("src");
        fs::create_dir_all(&nested).unwrap();
        // pi writes `null` when the user trusts the parent folder instead.
        fs::write(
            agent.join(TRUST_FILE),
            format!(
                r#"{{"{}": null, "{}": false}}"#,
                nested.to_string_lossy().replace('\\', "/"),
                project.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();

        assert_eq!(project_trust_decision(&agent, &nested), Some(false));
    }

    #[test]
    fn trusting_a_project_replaces_the_other_spelling_of_the_same_path() {
        let dir = TempDir::new("trust");
        let agent = dir.path().join("agent");
        fs::create_dir_all(&agent).unwrap();
        let project = dir.path().join("work");
        fs::create_dir_all(&project).unwrap();
        let forward = project.to_string_lossy().replace('\\', "/");
        fs::write(
            agent.join(TRUST_FILE),
            format!(r#"{{"{forward}": true, "unrelated": false}}"#),
        )
        .unwrap();

        set_project_trust(&agent, &project, false).unwrap();
        assert_eq!(project_trust_decision(&agent, &project), Some(false));
        let raw: Value =
            serde_json::from_str(&fs::read_to_string(agent.join(TRUST_FILE)).unwrap()).unwrap();
        let map = raw.as_object().unwrap();
        assert_eq!(map.len(), 2, "the other spelling must be gone: {map:?}");
        assert_eq!(map.get("unrelated"), Some(&Value::Bool(false)));
    }

    #[test]
    fn a_trust_file_we_cannot_read_is_not_overwritten() {
        let dir = TempDir::new("trust");
        let agent = dir.path().join("agent");
        fs::create_dir_all(&agent).unwrap();
        fs::write(agent.join(TRUST_FILE), "{oops").unwrap();

        assert!(set_project_trust(&agent, dir.path(), true).is_err());
        assert_eq!(fs::read_to_string(agent.join(TRUST_FILE)).unwrap(), "{oops");
        assert_eq!(project_trust_decision(&agent, dir.path()), None);
    }

    #[test]
    fn a_missing_ui_prefs_file_is_not_an_error() {
        let dir = TempDir::new("ui-prefs");
        let path = dir.path().join(DESKTOP_UI_FILE);
        let (prefs, bad) = load_ui_prefs_checked(&path);
        assert_eq!(prefs, UiPreferences::default());
        assert!(bad.is_none());
    }

    #[test]
    fn a_null_newer_key_does_not_shadow_an_older_one() {
        // An editor that adds the new key as `null` must not erase the old key
        // that still holds the user's choice.
        let obj: Map<String, Value> = serde_json::from_str(
            r#"{"riftEnabled": null, "purgeEnabled": false, "riftScope": null, "purgeScope": "custom"}"#,
        )
        .unwrap();
        let prefs = UiPreferences::from_object(&obj);
        assert!(!prefs.rift_enabled);
        assert_eq!(prefs.rift_scope, "custom");
    }

    #[test]
    fn toggling_one_package_keeps_object_entries_and_matches_the_version() {
        let dir = TempDir::new("ui-prefs");
        let path = dir.path().join(SETTINGS_FILE);
        // The object form is pi's: `source` is the package, the rest filters
        // which resources it loads.
        fs::write(
            &path,
            r#"{"packages": ["npm:alpha@1.2.0", {"source": "npm:beta", "skills": ["a"]}, "npm:gamma"]}"#,
        )
        .unwrap();

        // Disabling the versioned spelling must flip the entry, not add a second one.
        assert!(set_package_listed_at(&path, "npm:alpha", false).unwrap());
        let raw: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let list = raw["packages"].as_array().unwrap();
        assert_eq!(list.len(), 2, "{list:?}");
        // The object entry survives verbatim.
        assert_eq!(list[0]["source"], "npm:beta");
        assert_eq!(list[0]["skills"][0], "a");
        assert!(!set_package_listed_at(&path, "npm:alpha", false).unwrap());

        // Re-enabling appends the plain spelling; the object stays put.
        assert!(set_package_listed_at(&path, "npm:alpha", true).unwrap());
        let raw: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let list = raw["packages"].as_array().unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0]["source"], "npm:beta");
        assert_eq!(
            load_installed_packages_at(&path),
            vec![
                "npm:beta".to_string(),
                "npm:gamma".to_string(),
                "npm:alpha".to_string()
            ]
        );
    }

    #[test]
    fn a_scoped_package_is_not_confused_with_its_neighbours() {
        let dir = TempDir::new("scoped-packages");
        let path = dir.path().join(SETTINGS_FILE);
        fs::write(
            &path,
            r#"{"packages": ["npm:@a/one@1.0.0", "npm:@b/two", "npm:plain"]}"#,
        )
        .unwrap();

        // Disabling one scoped package must leave the other entries alone.
        assert!(set_package_listed_at(&path, "npm:@a/one", false).unwrap());
        assert_eq!(
            load_installed_packages_at(&path),
            vec!["npm:@b/two".to_string(), "npm:plain".to_string()]
        );
        // And the survivor is still recognised as installed.
        assert!(!set_package_listed_at(&path, "npm:@b/two@2.0.0", true).unwrap());
    }

    #[test]
    fn disabling_an_object_package_removes_the_whole_entry() {
        let dir = TempDir::new("object-packages");
        let path = dir.path().join(SETTINGS_FILE);
        fs::write(
            &path,
            r#"{"packages": [{"source": "npm:alpha@1.2.3", "skills": ["a"]}, "npm:beta"]}"#,
        )
        .unwrap();

        assert_eq!(
            load_installed_packages_at(&path),
            vec!["npm:alpha@1.2.3".to_string(), "npm:beta".to_string()]
        );
        // Already installed: appending a string form would be a second record.
        assert!(!set_package_listed_at(&path, "npm:alpha", true).unwrap());
        assert!(set_package_listed_at(&path, "npm:alpha", false).unwrap());
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("alpha"), "{raw}");
        assert_eq!(
            load_installed_packages_at(&path),
            vec!["npm:beta".to_string()]
        );
    }

    #[test]
    fn a_versioned_spec_and_a_bare_one_are_the_same_package() {
        // `pi install` writes what the user typed, so the file can hold
        // `npm:alpha@1.2.3` while the UI asks about `npm:alpha`. The read side
        // has to answer with the same rule the write side uses.
        let dir = TempDir::new("ui-prefs");
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"packages": ["npm:alpha@1.2.3"]}"#).unwrap();

        assert_eq!(
            load_installed_packages_at(&path),
            vec!["npm:alpha@1.2.3".to_string()]
        );
        assert_eq!(spec_identity("npm:alpha@1.2.3"), "npm:alpha");
        // A scoped name is not a version. Taking the scope marker as one made
        // every scoped package compare equal to `npm:`.
        assert_eq!(spec_identity("npm:@scope/pkg"), "npm:@scope/pkg");
        assert_eq!(spec_identity("npm:@scope/pkg@1.2.0"), "npm:@scope/pkg");
        assert_eq!(spec_identity("@scope/pkg"), "@scope/pkg");
        // Already listed: nothing to write, and the verbatim entry survives.
        assert!(!set_package_listed_at(&path, "npm:alpha", true).unwrap());
        assert_eq!(
            load_installed_packages_at(&path),
            vec!["npm:alpha@1.2.3".to_string()]
        );
    }

    #[test]
    fn a_context_window_written_as_a_float_is_still_read() {
        let dir = TempDir::new("ui-prefs");
        fs::write(
            dir.path().join(MODELS_FILE),
            r#"{"providers": {"p": {"models": [{"id": "m", "contextWindow": 131072.0}]}}}"#,
        )
        .unwrap();
        let providers = load_custom_providers_in(dir.path()).unwrap();
        let model = providers
            .iter()
            .flat_map(|provider| provider.models.iter())
            .find(|model| model.id == "m")
            .expect("model parsed");
        assert_eq!(model.context_window, Some(131072));
    }

    #[test]
    fn plugin_manifest_resolves_and_package_toggle_round_trips() {
        let agent_dir = TempDir::new("plugin-agent");
        let cwd_dir = TempDir::new("plugin-cwd");

        let settings_path = settings_file_in(agent_dir.path());
        fs::write(
            &settings_path,
            r#"{
  "packages": ["npm:pi-purge", "npm:pi-subagents"],
  "defaultModel": "deepseek-v4.1-flash"
}"#,
        )
        .unwrap();

        // An installed npm package with a `pi` manifest.
        let pkg_dir = agent_dir
            .path()
            .join("npm")
            .join("node_modules")
            .join("pi-purge");
        fs::create_dir_all(pkg_dir.join("extensions")).unwrap();
        fs::write(
            pkg_dir.join("package.json"),
            r#"{
  "name": "pi-purge",
  "version": "0.2.3",
  "description": "prompt experiments",
  "pi": { "extensions": ["./extensions/pi-purge.ts"] }
}"#,
        )
        .unwrap();
        fs::write(pkg_dir.join("extensions").join("pi-purge.ts"), "").unwrap();

        assert_eq!(
            load_installed_packages_at(&settings_path),
            vec!["npm:pi-purge".to_string(), "npm:pi-subagents".to_string()]
        );

        let resources = discover_extensions_and_skills_in(agent_dir.path(), cwd_dir.path());
        let pkg = resources
            .iter()
            .find(|res| res.kind == DiscoveredResourceKind::NpmPackage)
            .expect("npm package discovered");
        assert_eq!(pkg.name, "pi-purge");

        let detail = plugin_detail(pkg);
        assert_eq!(detail.version.as_deref(), Some("0.2.3"));
        assert_eq!(detail.package.as_deref(), Some("pi-purge"));
        assert_eq!(
            detail.resolved,
            vec![("扩展".to_string(), "./extensions/pi-purge.ts".to_string())]
        );

        // Disable = drop the spec, keep files and every other settings key.
        assert!(set_package_listed_at(&settings_path, "npm:pi-purge", false).unwrap());
        assert_eq!(
            load_installed_packages_at(&settings_path),
            vec!["npm:pi-subagents".to_string()]
        );
        let raw: Value =
            serde_json::from_str(&fs::read_to_string(&settings_path).unwrap()).unwrap();
        assert_eq!(raw["defaultModel"], "deepseek-v4.1-flash");
        assert!(pkg_dir.join("package.json").is_file());
        // Already absent -> no write needed.
        assert!(!set_package_listed_at(&settings_path, "npm:pi-purge", false).unwrap());
        // Re-enable puts it back at the end.
        assert!(set_package_listed_at(&settings_path, "npm:pi-purge", true).unwrap());
        assert_eq!(
            load_installed_packages_at(&settings_path),
            vec!["npm:pi-subagents".to_string(), "npm:pi-purge".to_string()]
        );
    }

    #[test]
    fn discover_extensions_skills_agents_and_npm() {
        let agent_dir = TempDir::new("discover-agent");
        let cwd_dir = TempDir::new("discover-cwd");

        // Global standalone extension + directory extension
        let g_ext = agent_dir.path().join("extensions");
        fs::create_dir_all(g_ext.join("my-dir-ext")).unwrap();
        fs::write(g_ext.join("standalone.ts"), "export default {}").unwrap();
        fs::write(
            g_ext.join("my-dir-ext").join("package.json"),
            r#"{"name":"dir-ext","description":"A directory extension"}"#,
        )
        .unwrap();

        // Global skill with frontmatter (disabled)
        let g_skill = agent_dir.path().join("skills").join("code-review");
        fs::create_dir_all(&g_skill).unwrap();
        fs::write(
            g_skill.join("SKILL.md"),
            "---\nname: code-review\ndescription: Reviews PRs\ndisable-model-invocation: true\n---\n# Body\n",
        )
        .unwrap();

        // Global agent
        let g_agents = agent_dir.path().join("agents");
        fs::create_dir_all(&g_agents).unwrap();
        fs::write(
            g_agents.join("planner.md"),
            "---\nname: planner\ndescription: Plans work\n---\n",
        )
        .unwrap();

        // Global npm package (scoped)
        let g_npm = agent_dir
            .path()
            .join("npm")
            .join("node_modules")
            .join("@pi")
            .join("plugin-git");
        fs::create_dir_all(&g_npm).unwrap();
        fs::write(
            g_npm.join("package.json"),
            r#"{"name":"@pi/plugin-git","description":"Git helpers"}"#,
        )
        .unwrap();

        // Project extension & skill
        let p_ext = cwd_dir.path().join(".pi").join("extensions");
        fs::create_dir_all(&p_ext).unwrap();
        fs::write(p_ext.join("local-tool.js"), "module.exports = {}").unwrap();

        let p_skill = cwd_dir.path().join(".pi").join("skills");
        fs::create_dir_all(&p_skill).unwrap();
        fs::write(
            p_skill.join("deploy.md"),
            "---\ndescription: Deploy guide\n---\n",
        )
        .unwrap();

        // Project npm package: `pi install -l` lands in `<cwd>/.pi/npm`.
        let p_npm = cwd_dir
            .path()
            .join(".pi")
            .join("npm")
            .join("node_modules")
            .join("project-plugin");
        fs::create_dir_all(&p_npm).unwrap();
        fs::write(
            p_npm.join("package.json"),
            r#"{"name":"project-plugin","description":"Local package"}"#,
        )
        .unwrap();

        let found = discover_extensions_and_skills_in(agent_dir.path(), cwd_dir.path());
        assert_eq!(found.len(), 8);

        let skill = found
            .iter()
            .find(|r| r.name == "code-review" && r.kind == DiscoveredResourceKind::Skill)
            .unwrap();
        assert_eq!(skill.scope, ResourceScope::Global);
        assert_eq!(skill.description.as_deref(), Some("Reviews PRs"));
        assert!(!skill.enabled);

        let npm = found
            .iter()
            .find(|r| r.name == "@pi/plugin-git" && r.kind == DiscoveredResourceKind::NpmPackage)
            .unwrap();
        assert_eq!(npm.description.as_deref(), Some("Git helpers"));

        let proj_npm = found
            .iter()
            .find(|r| r.name == "project-plugin" && r.kind == DiscoveredResourceKind::NpmPackage)
            .unwrap();
        assert_eq!(proj_npm.scope, ResourceScope::Project);
        assert_eq!(proj_npm.description.as_deref(), Some("Local package"));

        let proj_skill = found
            .iter()
            .find(|r| r.name == "deploy" && r.scope == ResourceScope::Project)
            .unwrap();
        assert_eq!(proj_skill.kind, DiscoveredResourceKind::Skill);
        assert!(proj_skill.enabled);
    }

    #[tokio::test]
    async fn endpoint_reachability_connects_to_local_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let accept_task = tokio::task::spawn_blocking(move || {
            let _ = listener.accept();
        });

        let url = format!("http://127.0.0.1:{}/v1/chat/completions", addr.port());
        let latency = test_endpoint_reachability(&url).await;
        assert!(latency.is_ok(), "expected Ok latency, got: {latency:?}");

        let _ = accept_task.await;
    }

    #[test]
    fn rift_prefs_round_trip_and_defaults() {
        let dir = TempDir::new("ui-prefs");
        let path = dir.path().join(DESKTOP_UI_FILE);

        // Missing file -> product defaults: extension installed, every row off.
        let defaults = load_ui_prefs_from(&path);
        assert!(defaults.rift_enabled);
        assert!(defaults.rift_source.is_empty());
        assert!(defaults.rift_profiles.is_empty());
        assert_eq!(defaults.rift_scope, "all");
        // The engine ships on: normalize + re-anchor are part of the product.
        assert!(defaults.rift_normalize);
        assert!(defaults.rift_anchor);

        let prefs = UiPreferences {
            rift_enabled: false,
            rift_source: "C:/prompts/me.md".to_string(),
            rift_normalize: false,
            rift_anchor: false,
            rift_profiles: vec![
                RiftProfilePref {
                    family: "deepseek".to_string(),
                    enabled: true,
                    persona: "builtin:default".to_string(),
                },
                RiftProfilePref {
                    family: "claude".to_string(),
                    enabled: true,
                    persona: "custom".to_string(),
                },
            ],
            ..UiPreferences::default()
        };
        save_ui_prefs_to(&path, &prefs).unwrap();
        assert_eq!(load_ui_prefs_from(&path), prefs);
        assert_eq!(load_ui_prefs_from(&path).close_action, CloseAction::Ask);

        // An unrelated writer keeps our keys intact.
        let mut obj = read_json_object_or_empty(&path, true).unwrap();
        obj.insert("theme".to_string(), Value::String("dark".to_string()));
        fs::write(
            &path,
            serde_json::to_string_pretty(&Value::Object(obj)).unwrap(),
        )
        .unwrap();
        let merged = load_ui_prefs_from(&path);
        assert!(!merged.rift_enabled);
        assert_eq!(merged.rift_source, "C:/prompts/me.md");
        assert_eq!(merged.rift_profiles.len(), 2);
        assert_eq!(
            merged.rift_profiles[1].persona, "custom",
            "unknown keys must not reset ours"
        );
    }

    #[test]
    fn pre_rename_keys_are_still_honoured() {
        // The keys have been renamed twice: `desktopPurge*` (pre-0.2) ->
        // `purge*` (0.2-0.6) -> `rift*` (project renamed to rift-agent).
        // Reading either older generation must not silently reset every switch.
        let dir = TempDir::new("ui-prefs-legacy");
        let path = dir.path().join(DESKTOP_UI_FILE);

        let oldest = serde_json::json!({
            "darkMode": true,
            "desktopPurgeEnabled": false,
            "desktopPurgeSource": "C:/prompts/old.md",
            "desktopPurgeNormalize": false,
            "desktopPurgeAnchor": false,
            "desktopPurgeScope": "deepseek",
            "desktopReHandbook": false,
            "desktopPurgeProfiles": [
                { "family": "DeepSeek", "enabled": true, "persona": "builtin:default" }
            ]
        });
        fs::write(&path, serde_json::to_string_pretty(&oldest).unwrap()).unwrap();

        let prefs = load_ui_prefs_from(&path);
        assert!(prefs.dark_mode);
        assert!(!prefs.rift_enabled);
        assert_eq!(prefs.rift_source, "C:/prompts/old.md");
        assert!(!prefs.rift_normalize);
        assert!(!prefs.rift_anchor);
        assert_eq!(prefs.rift_scope, "deepseek");
        assert!(!prefs.re_handbook);
        assert_eq!(prefs.rift_profiles.len(), 1);
        assert_eq!(prefs.rift_profiles[0].family, "deepseek");

        // Saving rewrites them under the newest names and drops the old ones.
        save_ui_prefs_to(&path, &prefs).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"riftEnabled\""));
        assert!(!raw.contains("desktopPurge"));
        assert_eq!(load_ui_prefs_from(&path), prefs);

        // The middle generation, which is what builds up to 0.6 wrote. Its
        // keys are not `desktop*` and not `rift*`, so both fallbacks matter.
        let middle = serde_json::json!({
            "purgeEnabled": false,
            "purgeSource": "C:/prompts/mid.md",
            "purgeScope": "claude",
            "purgeProfiles": [
                { "family": "claude", "enabled": false, "persona": "builtin:pi-full" }
            ]
        });
        fs::write(&path, serde_json::to_string_pretty(&middle).unwrap()).unwrap();
        let mid = load_ui_prefs_from(&path);
        assert!(!mid.rift_enabled);
        assert_eq!(mid.rift_source, "C:/prompts/mid.md");
        assert_eq!(mid.rift_scope, "claude");
        assert_eq!(mid.rift_profiles[0].persona, "builtin:pi-full");

        // When both generations are present the newest name wins.
        let both = serde_json::json!({
            "riftEnabled": true,
            "purgeEnabled": false,
            "desktopPurgeEnabled": false
        });
        fs::write(&path, serde_json::to_string_pretty(&both).unwrap()).unwrap();
        assert!(load_ui_prefs_from(&path).rift_enabled);
    }

    #[test]
    fn close_action_round_trips_and_honours_the_legacy_key() {
        let dir = TempDir::new("ui-prefs-close");
        let path = dir.path().join(DESKTOP_UI_FILE);

        assert_eq!(
            load_ui_prefs_from(&path).close_action,
            CloseAction::Ask,
            "a missing file still asks on the first close"
        );

        let prefs = UiPreferences {
            close_action: CloseAction::Tray,
            ..UiPreferences::default()
        };
        save_ui_prefs_to(&path, &prefs).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"closeAction\""));
        assert!(raw.contains("\"tray\""));
        assert_eq!(load_ui_prefs_from(&path).close_action, CloseAction::Tray);

        let quit = UiPreferences {
            close_action: CloseAction::Quit,
            ..UiPreferences::default()
        };
        save_ui_prefs_to(&path, &quit).unwrap();
        assert_eq!(load_ui_prefs_from(&path).close_action, CloseAction::Quit);

        fs::write(&path, r#"{"desktopCloseAction": "tray"}"#).unwrap();
        assert_eq!(load_ui_prefs_from(&path).close_action, CloseAction::Tray);

        fs::write(
            &path,
            r#"{"closeAction": "quit", "desktopCloseAction": "tray"}"#,
        )
        .unwrap();
        assert_eq!(
            load_ui_prefs_from(&path).close_action,
            CloseAction::Quit,
            "the newest key wins when both generations are present"
        );

        fs::write(&path, r#"{"closeAction": "nope"}"#).unwrap();
        assert_eq!(load_ui_prefs_from(&path).close_action, CloseAction::Ask);
    }

    #[test]
    fn parse_host_port_handles_schemes_ports_and_ipv6() {
        assert_eq!(
            parse_host_port("https://api.openai.com/v1").unwrap(),
            "api.openai.com:443"
        );
        assert_eq!(
            parse_host_port("http://localhost:11434/v1").unwrap(),
            "localhost:11434"
        );
        assert_eq!(
            parse_host_port("http://[::1]:8080/api").unwrap(),
            "[::1]:8080"
        );
        // Schemes are case-insensitive; the old prefix match called this
        // "unsupported".
        assert_eq!(
            parse_host_port("HTTPS://api.openai.com/v1").unwrap(),
            "api.openai.com:443"
        );
        assert!(parse_host_port("").is_err());
        assert!(parse_host_port("ftp://example.com").is_err());
    }
}
