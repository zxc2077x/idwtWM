//! idwt / niri Lua config parsing.
//!
//! Configuration is evaluated in a sandboxed Lua 5.4 VM (`crate::lua`) and deserialized into
//! strongly-typed `*Part` structs which are merged on top of `Config::default()`.

#[macro_use]
extern crate tracing;

use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use miette::{miette, Context as _, IntoDiagnostic as _};
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

#[macro_use]
pub mod macros;

pub mod animations;
pub mod appearance;
pub mod binds;
pub mod debug;
pub mod error;
pub mod gestures;
pub mod input;
pub mod layer_rule;
pub mod layout;
pub mod lua;
pub mod misc;
pub mod output;
pub mod recent_windows;
pub mod utils;
pub mod window_rule;
pub mod workspace;

pub use crate::animations::{Animation, Animations};
pub use crate::appearance::*;
pub use crate::binds::*;
pub use crate::debug::Debug;
pub use crate::error::ConfigParseResult;
pub use crate::gestures::Gestures;
pub use crate::input::{Input, ModKey, ScrollMethod, TrackLayout, WarpMouseToFocusMode, Xkb};
pub use crate::layer_rule::LayerRule;
pub use crate::layout::*;
pub use crate::lua::{HookCommand, LuaConfigError, LuaHooksRuntime, LuaHooksSource};
pub use crate::misc::*;
pub use crate::output::{Output, OutputName, Outputs, Position, Vrr};
use crate::recent_windows::RecentWindowsPart;
pub use crate::recent_windows::{MruDirection, MruFilter, MruPreviews, MruScope, RecentWindows};
pub use crate::utils::FloatOrInt;
use crate::utils::{Flag, MergeWith as _};
pub use crate::window_rule::{
    FloatingPosition, OnXdgActivate, PopupsRule, RelativeTo, ResolvedPopupsRules, WindowRule,
};
pub use crate::workspace::{Workspace, WorkspaceLayoutPart};

#[derive(Debug, Default, PartialEq)]
pub struct Config {
    pub input: Input,
    pub outputs: Outputs,
    pub spawn_at_startup: Vec<SpawnAtStartup>,
    pub spawn_sh_at_startup: Vec<SpawnShAtStartup>,
    pub layout: Layout,
    pub prefer_no_csd: bool,
    pub cursor: Cursor,
    pub screenshot_path: ScreenshotPath,
    pub clipboard: Clipboard,
    pub hotkey_overlay: HotkeyOverlay,
    pub config_notification: ConfigNotification,
    pub animations: Animations,
    pub blur: Blur,
    pub gestures: Gestures,
    pub overview: Overview,
    pub environment: Environment,
    pub xwayland_satellite: XwaylandSatellite,
    pub window_rules: Vec<WindowRule>,
    pub layer_rules: Vec<LayerRule>,
    pub binds: Binds,
    pub switch_events: SwitchBinds,
    pub debug: Debug,
    pub workspaces: Vec<Workspace>,
    pub recent_windows: RecentWindows,
    pub hooks_source: Option<LuaHooksSource>,
}

#[derive(Debug, Clone)]
pub enum ConfigPath {
    /// Explicitly set config path.
    ///
    /// Load the config only from this path, never create it.
    Explicit(PathBuf),

    /// Default config path.
    ///
    /// Prioritize the user path, fallback to the system path, fallback to creating the user path
    /// at compositor startup.
    Regular {
        /// User config path, usually `$XDG_CONFIG_HOME/idwt/config.lua`.
        user_path: PathBuf,
        /// System config path, usually `/etc/idwt/config.lua`.
        system_path: PathBuf,
    },
}

fn deserialize_workspaces<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Workspace>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum WsListEntry {
        Name(String),
        Full(Workspace),
    }

    fn de_one_or_many<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum OneOrMany {
            One(String),
            Many(Vec<String>),
        }
        match OneOrMany::deserialize(d)? {
            OneOrMany::One(s) => Ok(vec![s]),
            OneOrMany::Many(v) => Ok(v),
        }
    }

    #[derive(Default, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    struct WsMapEntry {
        #[serde(default, deserialize_with = "de_one_or_many")]
        open_on_output: Vec<String>,
        layout: Option<WorkspaceLayoutPart>,
    }

    struct WorkspacesVisitor;

    impl<'de> Visitor<'de> for WorkspacesVisitor {
        type Value = Vec<Workspace>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a list of workspaces or a table mapping workspace names to configs")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut rv = Vec::new();
            while let Some(entry) = seq.next_element::<WsListEntry>()? {
                let ws = match entry {
                    WsListEntry::Name(name) => Workspace {
                        name: crate::workspace::WorkspaceName(name),
                        open_on_output: Vec::new(),
                        layout: None,
                    },
                    WsListEntry::Full(ws) => ws,
                };
                if rv
                    .iter()
                    .any(|prev: &Workspace| prev.name.0.eq_ignore_ascii_case(&ws.name.0))
                {
                    return Err(de::Error::custom(format!(
                        "duplicate named workspace: {}",
                        ws.name.0
                    )));
                }
                rv.push(ws);
            }
            Ok(rv)
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut rv = Vec::new();
            while let Some((name, entry)) = map.next_entry::<String, WsMapEntry>()? {
                if rv
                    .iter()
                    .any(|prev: &Workspace| prev.name.0.eq_ignore_ascii_case(&name))
                {
                    return Err(de::Error::custom(format!(
                        "duplicate named workspace: {name}"
                    )));
                }
                rv.push(Workspace {
                    name: crate::workspace::WorkspaceName(name),
                    open_on_output: entry.open_on_output,
                    layout: entry.layout,
                });
            }
            Ok(rv)
        }
    }

    deserializer.deserialize_any(WorkspacesVisitor)
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LuaConfigPart {
    input: Option<crate::input::InputPart>,
    outputs: Option<Outputs>,
    spawn_at_startup: Vec<SpawnAtStartup>,
    spawn_sh_at_startup: Vec<SpawnShAtStartup>,
    layout: Option<LayoutPart>,
    prefer_no_csd: Option<Flag>,
    cursor: Option<CursorPart>,
    screenshot_path: Option<ScreenshotPath>,
    clipboard: Option<ClipboardPart>,
    hotkey_overlay: Option<HotkeyOverlayPart>,
    config_notification: Option<ConfigNotificationPart>,
    animations: Option<crate::animations::AnimationsPart>,
    blur: Option<BlurPart>,
    gestures: Option<crate::gestures::GesturesPart>,
    overview: Option<OverviewPart>,
    environment: Option<Environment>,
    xwayland_satellite: Option<XwaylandSatellitePart>,
    window_rules: Vec<WindowRule>,
    layer_rules: Vec<LayerRule>,
    binds: Option<Binds>,
    switch_events: Option<SwitchBinds>,
    debug: Option<crate::debug::DebugPart>,
    #[serde(default, deserialize_with = "deserialize_workspaces")]
    workspaces: Vec<Workspace>,
    recent_windows: Option<RecentWindowsPart>,
}

impl From<LuaConfigPart> for Config {
    fn from(mut part: LuaConfigPart) -> Self {
        let mut config = Config::default();

        if let Some(input) = part.input {
            config.input.merge_with(&input);
        }
        if let Some(outputs) = part.outputs {
            config.outputs = outputs;
        }
        config.spawn_at_startup = part.spawn_at_startup;
        config.spawn_sh_at_startup = part.spawn_sh_at_startup;
        if let Some(mut layout) = part.layout {
            if let Some(border) = layout.border.as_mut() {
                if !border.on && !border.off {
                    border.on = true;
                }
            }
            config.layout.merge_with(&layout);
        }
        if let Some(prefer_no_csd) = part.prefer_no_csd {
            config.prefer_no_csd = prefer_no_csd.0;
        }
        if let Some(cursor) = part.cursor {
            config.cursor.merge_with(&cursor);
        }
        if let Some(screenshot_path) = part.screenshot_path {
            config.screenshot_path = screenshot_path;
        }
        if let Some(clipboard) = part.clipboard {
            config.clipboard.merge_with(&clipboard);
        }
        if let Some(hotkey_overlay) = part.hotkey_overlay {
            config.hotkey_overlay.merge_with(&hotkey_overlay);
        }
        if let Some(config_notification) = part.config_notification {
            config.config_notification.merge_with(&config_notification);
        }
        if let Some(animations) = part.animations {
            config.animations.merge_with(&animations);
        }
        if let Some(blur) = part.blur {
            config.blur.merge_with(&blur);
        }
        if let Some(gestures) = part.gestures {
            config.gestures.merge_with(&gestures);
        }
        if let Some(overview) = part.overview {
            config.overview.merge_with(&overview);
        }
        if let Some(environment) = part.environment {
            config.environment = environment;
        }
        if let Some(xwayland_satellite) = part.xwayland_satellite {
            config.xwayland_satellite.merge_with(&xwayland_satellite);
        }
        config.window_rules = part.window_rules;
        config.layer_rules = part.layer_rules;
        if let Some(binds) = part.binds {
            config.binds = binds;
        }
        if let Some(switch_events) = part.switch_events {
            config.switch_events.merge_with(&switch_events);
        }
        if let Some(debug) = part.debug {
            config.debug.merge_with(&debug);
        }
        config.workspaces = part.workspaces;
        if let Some(recent_windows) = part.recent_windows.take() {
            if recent_windows.binds.is_some() {
                config.recent_windows.binds.clear();
            }
            config.recent_windows.merge_with(&recent_windows);
        }

        config
    }
}

impl Config {
    pub fn load_default() -> Self {
        let res = Config::parse(
            Path::new("default-config.lua"),
            include_str!("../../resources/default-config.lua"),
        );

        // Includes in the default config can break its parsing at runtime.
        assert!(
            res.includes.is_empty(),
            "default config must not have includes",
        );

        res.config.unwrap()
    }

    pub fn load(path: &Path) -> ConfigParseResult<Self, miette::Report> {
        let contents = match fs::read_to_string(path) {
            Ok(x) => x,
            Err(err) => {
                return ConfigParseResult::from_err(
                    miette!(err).context(format!("error reading {path:?}")),
                );
            }
        };

        Self::parse(path, &contents).map_config_res(|res| {
            let config = res.context("error parsing")?;
            debug!("loaded config from {path:?}");
            Ok(config)
        })
    }

    pub fn parse(path: &Path, text: &str) -> ConfigParseResult<Self, LuaConfigError> {
        let (res, includes) =
            crate::lua::eval_lua_config_with_hooks::<LuaConfigPart>(Some(path), text);
        ConfigParseResult {
            config: res.map(|(part, has_hooks)| {
                let mut config = Config::from(part);
                if has_hooks {
                    config.hooks_source = Some(LuaHooksSource {
                        path: Some(path.to_path_buf()),
                        text: text.to_owned(),
                    });
                }
                config
            }),
            includes,
        }
    }

    pub fn parse_mem(text: &str) -> Result<Self, LuaConfigError> {
        let (res, _) = crate::lua::eval_lua_config_with_hooks::<LuaConfigPart>(None, text);
        res.map(|(part, has_hooks)| {
            let mut config = Config::from(part);
            if has_hooks {
                config.hooks_source = Some(LuaHooksSource {
                    path: None,
                    text: text.to_owned(),
                });
            }
            config
        })
    }

    pub fn parse_lua(path: &Path, text: &str) -> ConfigParseResult<Self, LuaConfigError> {
        Self::parse(path, text)
    }

    pub fn parse_lua_mem(text: &str) -> Result<Self, LuaConfigError> {
        Self::parse_mem(text)
    }
}

impl ConfigPath {
    /// Loads the config, returns an error if it doesn't exist.
    pub fn load(&self) -> ConfigParseResult<Config, miette::Report> {
        let _span = tracy_client::span!("ConfigPath::load");

        self.load_inner(|user_path, system_path| {
            Err(miette!(
                "no config file found; create one at {user_path:?} or {system_path:?}",
            ))
        })
        .map_config_res(|res| res.context("error loading config"))
    }

    /// Loads the config, or creates it if it doesn't exist.
    ///
    /// Returns a tuple containing the path that was created, if any, and the loaded config.
    ///
    /// If the config was created, but for some reason could not be read afterwards,
    /// this may return `(Some(_), Err(_))`.
    pub fn load_or_create(&self) -> (Option<&Path>, ConfigParseResult<Config, miette::Report>) {
        let _span = tracy_client::span!("ConfigPath::load_or_create");

        let mut created_at = None;

        let result = self
            .load_inner(|user_path, _| {
                Self::create(user_path, &mut created_at)
                    .map(|()| user_path)
                    .with_context(|| format!("error creating config at {user_path:?}"))
            })
            .map_config_res(|res| res.context("error loading config"));

        (created_at, result)
    }

    fn load_inner<'a>(
        &'a self,
        maybe_create: impl FnOnce(&'a Path, &'a Path) -> miette::Result<&'a Path>,
    ) -> ConfigParseResult<Config, miette::Report> {
        let path = match self {
            ConfigPath::Explicit(path) => path.as_path(),
            ConfigPath::Regular {
                user_path,
                system_path,
            } => {
                if user_path.exists() {
                    user_path.as_path()
                } else if system_path.exists() {
                    system_path.as_path()
                } else {
                    match maybe_create(user_path.as_path(), system_path.as_path()) {
                        Ok(x) => x,
                        Err(err) => return ConfigParseResult::from_err(miette!(err)),
                    }
                }
            }
        };
        Config::load(path)
    }

    fn create<'a>(path: &'a Path, created_at: &mut Option<&'a Path>) -> miette::Result<()> {
        if let Some(default_parent) = path.parent() {
            fs::create_dir_all(default_parent)
                .into_diagnostic()
                .with_context(|| format!("error creating config directory {default_parent:?}"))?;
        }

        // Create the config and fill it with the default config if it doesn't exist.
        let mut new_file = match File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path)
        {
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
            res => res,
        }
        .into_diagnostic()
        .with_context(|| format!("error opening config file at {path:?}"))?;

        *created_at = Some(path);

        let default = include_bytes!("../../resources/default-config.lua");

        new_file
            .write_all(default)
            .into_diagnostic()
            .with_context(|| format!("error writing default config to {path:?}"))?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use smithay::input::keyboard::Keysym;

    use super::*;

    #[test]
    fn can_create_default_config() {
        let cfg = Config::load_default();
        assert!(cfg.prefer_no_csd);
        assert!(cfg.hotkey_overlay.skip_at_startup);
        assert!(cfg.input.keyboard.numlock);
        assert!(cfg.input.touchpad.tap);
        assert!(cfg.input.touchpad.natural_scroll);
        assert!(!cfg.binds.0.is_empty());
        assert_eq!(cfg.recent_windows.binds.len(), 4);
    }

    #[test]
    fn default_repeat_params() {
        let config = Config::parse_mem("").unwrap();
        assert_eq!(config.input.keyboard.repeat_delay, 600);
        assert_eq!(config.input.keyboard.repeat_rate, 25);
    }

    #[track_caller]
    fn do_parse(text: &str) -> Config {
        Config::parse_mem(text)
            .map_err(miette::Report::new)
            .unwrap()
    }

    fn find_bind<'a>(config: &'a Config, key: &str) -> &'a Bind {
        let parsed = key.parse::<Key>().unwrap();
        config
            .binds
            .0
            .iter()
            .find(|b| b.key == parsed)
            .unwrap_or_else(|| panic!("bind `{key}` not found"))
    }

    /// Asserts that parsing fails with an error message containing `message`.
    #[track_caller]
    fn assert_parse_error(text: &str, message: &str) {
        let err = match Config::parse_mem(text) {
            Ok(_) => panic!("expected a parse error for:\n{text}"),
            Err(err) => err.to_string(),
        };

        assert!(
            err.contains(message),
            "expected {message:?} in parse error:\n{err}"
        );
    }

    #[test]
    fn parse_release_binds_for_supported_triggers() {
        do_parse(
            r#"
            return {
                binds = {
                    ["Mod+MouseLeft"] = { release = "close_window" },
                    ["Mod+Q"] = { press = "close_window", release = "close_window" },
                },
            }
            "#,
        );
    }

    #[test]
    fn parse_release_binds_for_unsupported_triggers() {
        assert_parse_error(
            r#"
            return {
                binds = {
                    ["Mod+WheelScrollDown"] = { release = "toggle_overview" },
                },
            }
            "#,
            "release sections are not supported for scroll binds",
        );
        assert_parse_error(
            r#"
            return {
                binds = {
                    ["Mod+TouchpadScrollDown"] = { release = "toggle_overview" },
                },
            }
            "#,
            "release sections are not supported for scroll binds",
        );
    }

    #[test]
    fn parse_bind_repeat_on_release_only() {
        assert_parse_error(
            r#"
            return {
                binds = {
                    ["Mod+Q"] = { key_repeat = true, release = "close_window" },
                },
            }
            "#,
            "release-only binds cannot repeat",
        );

        do_parse(
            r#"
            return {
                binds = {
                    ["Mod+T"] = { key_repeat = true, spawn = { "alacritty" } },
                    ["Mod+Q"] = { key_repeat = true, press = "close_window", release = "close_window" },
                    ["Mod+W"] = { release = "close_window" },
                    ["Mod+E"] = { key_repeat = false, release = "close_window" },
                },
            }
            "#,
        );
    }

    #[test]
    fn parse_bind_pass_through() {
        let config = do_parse(
            r#"
            return {
                binds = {
                    ["Mod+A"] = { action = "close_window", pass_through = true },
                    ["Mod+B"] = { action = "close_window", pass_through = false },
                    ["Mod+C"] = "close_window",
                },
            }
            "#,
        );

        assert_eq!(find_bind(&config, "Mod+A").pass_through, Some(true));
        assert_eq!(find_bind(&config, "Mod+B").pass_through, Some(false));
        assert_eq!(find_bind(&config, "Mod+C").pass_through, None);
    }

    #[test]
    fn parse_bind_pass_through_on_pointer_binds() {
        assert_parse_error(
            r#"
            return {
                binds = {
                    ["Mod+MouseLeft"] = { action = "close_window", pass_through = true },
                },
            }
            "#,
            "pass_through is only supported for keyboard binds",
        );
    }

    #[test]
    fn parse_bind_section_errors() {
        assert_parse_error(
            r#"
            return {
                binds = {
                    ["Mod+Q"] = { action = "close_window", press = "center_column" },
                },
            }
            "#,
            "cannot mix direct actions with press/release sections",
        );

        assert_parse_error(
            r#"
            return {
                binds = {
                    ["Mod+Q"] = { close_window = true, center_column = true },
                },
            }
            "#,
            "only one action is allowed per keybind",
        );

        assert_parse_error(
            r#"
            return {
                binds = {
                    ["Mod+Q"] = { center_column = true, release = "close_window" },
                },
            }
            "#,
            "cannot mix direct actions with press/release sections",
        );
    }

    #[test]
    fn parse_bind_bound_action() {
        let config = do_parse(
            r#"
            return {
                binds = {
                    ["Mod+A"] = "close_window",
                    ["Mod+B"] = { press = "close_window" },
                    ["Mod+C"] = { release = "toggle_overview" },
                    ["Mod+D"] = { press = "close_window", release = "toggle_overview" },
                },
            }
            "#,
        );

        assert!(matches!(
            find_bind(&config, "Mod+A").action,
            BoundAction::Press(Action::CloseWindow)
        ));
        assert!(matches!(
            find_bind(&config, "Mod+B").action,
            BoundAction::Press(Action::CloseWindow)
        ));
        assert!(matches!(
            find_bind(&config, "Mod+C").action,
            BoundAction::Release(Action::ToggleOverview)
        ));
        assert!(matches!(
            find_bind(&config, "Mod+D").action,
            BoundAction::Both {
                press: Action::CloseWindow,
                release: Action::ToggleOverview,
            }
        ));
    }

    #[test]
    fn parse_bare_modifier_keys() {
        let config = do_parse(
            r#"
            return {
                binds = {
                    ["Mod"] = { release = "toggle_overview" },
                    ["Ctrl"] = { release = "close_window" },
                    ["Shift"] = { release = "close_window" },
                    ["Alt"] = { release = "close_window" },
                    ["Super"] = { release = "close_window" },
                    ["Mod5"] = { release = "close_window" },
                    ["Mod3"] = { release = "close_window" },
                    ["Ctrl+Alt_L"] = { release = "close_window" },
                },
            }
            "#,
        );

        assert_eq!(find_bind(&config, "Mod").key.trigger, Trigger::CompositorMod);
        assert_eq!(
            find_bind(&config, "Ctrl").key.trigger,
            Trigger::Modifier(ModKey::Ctrl)
        );
        assert_eq!(
            find_bind(&config, "Shift").key.trigger,
            Trigger::Modifier(ModKey::Shift)
        );
        assert_eq!(
            find_bind(&config, "Alt").key.trigger,
            Trigger::Modifier(ModKey::Alt)
        );
        assert_eq!(
            find_bind(&config, "Super").key.trigger,
            Trigger::Modifier(ModKey::Super)
        );
        assert_eq!(
            find_bind(&config, "Mod5").key.trigger,
            Trigger::Modifier(ModKey::IsoLevel3Shift)
        );
        assert_eq!(
            find_bind(&config, "Mod3").key.trigger,
            Trigger::Modifier(ModKey::IsoLevel5Shift)
        );
        let ctrl_alt_l = find_bind(&config, "Ctrl+Alt_L");
        assert_eq!(ctrl_alt_l.key.trigger, Trigger::Keysym(Keysym::Alt_L));
        assert_eq!(ctrl_alt_l.key.modifiers, Modifiers::CTRL | Modifiers::ALT);
    }

    #[test]
    fn parse_bind_conflicting_modifier_keys() {
        assert_parse_error(
            r#"
            return {
                binds = {
                    ["Alt"] = { release = "toggle_overview" },
                    ["Alt_L"] = { release = "close_window" },
                },
            }
            "#,
            "conflicting keybind",
        );
        assert_parse_error(
            r#"
            return {
                recent_windows = {
                    binds = {
                        ["Alt+Control_L"] = "next_window",
                        ["Alt+Ctrl"] = "next_window",
                    },
                },
            }
            "#,
            "conflicting keybind",
        );

        do_parse(
            r#"
            return {
                binds = {
                    ["Alt_L"] = { release = "close_window" },
                    ["Alt_R"] = { release = "center_column" },
                },
            }
            "#,
        );

        let config = do_parse(
            r#"
            return {
                binds = {
                    ["Alt_L"] = { release = "close_window" },
                },
            }
            "#,
        );
        assert!(config.binds.0[0].key.trigger.is_modifier());
    }

    #[test]
    fn parse_recent_windows_bind_modifier() {
        do_parse(
            r#"
            return {
                recent_windows = {
                    binds = {
                        ["Ctrl+Alt_L"] = "next_window",
                        ["Ctrl+Shift"] = "next_window",
                    },
                },
            }
            "#,
        );

        assert_parse_error(
            r#"
            return {
                recent_windows = {
                    binds = {
                        ["Alt_L"] = "next_window",
                    },
                },
            }
            "#,
            "must have a modifier key",
        );
        assert_parse_error(
            r#"
            return {
                recent_windows = {
                    binds = {
                        ["Alt+Alt_L"] = "next_window",
                    },
                },
            }
            "#,
            "must have a modifier key",
        );
        assert_parse_error(
            r#"
            return {
                recent_windows = {
                    binds = {
                        ["Tab"] = "next_window",
                    },
                },
            }
            "#,
            "must have a modifier key",
        );
        assert_parse_error(
            r#"
            return {
                recent_windows = {
                    binds = {
                        ["Alt+MouseLeft"] = "next_window",
                    },
                },
            }
            "#,
            "must be a keyboard key",
        );
    }

    #[test]
    fn parse_bind_redundant_modifiers_are_the_same_bind() {
        assert_parse_error(
            r#"
            return {
                binds = {
                    ["Alt_L"] = "close_window",
                    ["Alt+Alt_L"] = "center_column",
                },
            }
            "#,
            "duplicate keybind",
        );
        assert_parse_error(
            r#"
            return {
                binds = {
                    ["Alt"] = "close_window",
                    ["Alt+Alt"] = "center_column",
                },
            }
            "#,
            "duplicate keybind",
        );
        assert_parse_error(
            r#"
            return {
                binds = {
                    ["Mod"] = "close_window",
                    ["Mod+Mod"] = "center_column",
                },
            }
            "#,
            "duplicate keybind",
        );
        assert_parse_error(
            r#"
            return {
                recent_windows = {
                    binds = {
                        ["Alt+Control_L"] = "next_window",
                        ["Alt+Ctrl+Control_L"] = "next_window",
                    },
                },
            }
            "#,
            "duplicate keybind",
        );
    }

    #[test]
    fn parse_on_xdg_activate() {
        let parsed = do_parse(
            r#"
            return {
                window_rules = {
                    { on_xdg_activate = "ignore" },
                    { on_xdg_activate = "set-urgent" },
                    { on_xdg_activate = "focus" },
                },
            }
            "#,
        );

        assert_eq!(
            parsed
                .window_rules
                .iter()
                .map(|rule| rule.on_xdg_activate)
                .collect::<Vec<_>>(),
            vec![
                Some(OnXdgActivate::Ignore),
                Some(OnXdgActivate::SetUrgent),
                Some(OnXdgActivate::Focus),
            ]
        );
    }
}
