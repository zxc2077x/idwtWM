use std::cell::RefCell;
use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use miette::Diagnostic;
use mlua::{Function, HookTriggers, Lua, LuaOptions, LuaSerdeExt, StdLib, Table, Value, VmState};
use serde::de::DeserializeOwned;
use serde::Serialize;

const LUA_MEMORY_LIMIT_BYTES: usize = 16 * 1024 * 1024;
const LUA_HOOK_STEP: u32 = 10_000;
const LUA_MAX_TICKS: usize = 500; // 5,000,000 instructions
const LUA_EVENT_HOOK_MAX_TICKS: usize = 50; // 500,000 instructions per event callback

pub const VALID_HOOK_NAMES: &[&str] = &[
    "on_window_open",
    "on_window_change",
    "on_window_close",
    "on_window_focus",
    "on_workspace_switch",
    "on_overview_toggle",
    "on_config_reload",
    "on_screenshot",
    "on_keyboard_layout",
    "on_touchpad_toggle",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LuaHooksSource {
    pub path: Option<PathBuf>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HookCommand {
    Spawn(Vec<String>),
    SpawnSh(String),
    Action(crate::Action),
    Log(String),
}

pub struct LuaHooksRuntime {
    lua: Lua,
    ticks: Arc<AtomicUsize>,
    commands: Rc<RefCell<Vec<HookCommand>>>,
    registered: HashSet<String>,
}

impl fmt::Debug for LuaHooksRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LuaHooksRuntime")
            .field("registered", &self.registered)
            .finish()
    }
}

thread_local! {
    static ACTIVE_BASE_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static ACTIVE_INCLUDES: RefCell<Option<Rc<RefCell<Vec<PathBuf>>>>> = const { RefCell::new(None) };
}

struct PathContextGuard {
    prev_dir: Option<PathBuf>,
    prev_includes: Option<Rc<RefCell<Vec<PathBuf>>>>,
}

impl PathContextGuard {
    fn enter(base_dir: Option<PathBuf>, includes: Rc<RefCell<Vec<PathBuf>>>) -> Self {
        let prev_dir = ACTIVE_BASE_DIR
            .with(|cell| std::mem::replace(&mut *cell.borrow_mut(), base_dir));
        let prev_includes = ACTIVE_INCLUDES.with(|cell| cell.borrow_mut().replace(includes));
        Self {
            prev_dir,
            prev_includes,
        }
    }
}

impl Drop for PathContextGuard {
    fn drop(&mut self) {
        ACTIVE_BASE_DIR.with(|cell| *cell.borrow_mut() = self.prev_dir.take());
        ACTIVE_INCLUDES.with(|cell| *cell.borrow_mut() = self.prev_includes.take());
    }
}

pub(crate) fn resolve_and_track_path(path: &Path) -> Result<PathBuf, String> {
    let resolved = if let Ok(rest) = path.strip_prefix("~") {
        let home = std::env::home_dir()
            .ok_or_else(|| format!("error retrieving home directory to expand {:?}", path))?;
        home.join(rest)
    } else if path.is_relative() {
        ACTIVE_BASE_DIR.with(|cell| match cell.borrow().as_deref() {
            Some(base) => base.join(path),
            None => path.to_path_buf(),
        })
    } else {
        path.to_path_buf()
    };

    ACTIVE_INCLUDES.with(|cell| {
        if let Some(includes) = cell.borrow().as_ref() {
            let mut list = includes.borrow_mut();
            if !list.contains(&resolved) {
                list.push(resolved.clone());
            }
        }
    });

    Ok(resolved)
}

#[derive(Debug, Clone)]
pub struct LuaConfigError {
    pub message: String,
}

impl LuaConfigError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for LuaConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl Error for LuaConfigError {}
impl Diagnostic for LuaConfigError {}

impl From<mlua::Error> for LuaConfigError {
    fn from(err: mlua::Error) -> Self {
        Self::new(err.to_string())
    }
}

fn resolve_module_path(base_dir: &Path, modname: &str) -> Result<PathBuf, mlua::Error> {
    let trimmed = modname.strip_suffix(".lua").unwrap_or(modname);
    let rel_str = trimmed.replace('.', "/");
    let rel = Path::new(&rel_str);

    if rel.as_os_str().is_empty() {
        return Err(mlua::Error::runtime("require(): empty module name"));
    }

    for comp in rel.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            _ => {
                return Err(mlua::Error::runtime(format!(
                    "require(\"{modname}\"): path traversal is not allowed"
                )));
            }
        }
    }

    let direct = base_dir.join(format!("{rel_str}.lua"));
    if direct.is_file() {
        return Ok(direct);
    }

    let init = base_dir.join(rel).join("init.lua");
    if init.is_file() {
        return Ok(init);
    }

    Err(mlua::Error::runtime(format!(
        "require(\"{modname}\"): module not found in {}",
        base_dir.display()
    )))
}

fn install_idwt_api(
    lua: &Lua,
    commands: Option<Rc<RefCell<Vec<HookCommand>>>>,
) -> mlua::Result<()> {
    let idwt = lua.create_table()?;

    let spawn_q = commands.clone();
    idwt.set(
        "spawn",
        lua.create_function(move |lua, cmd: Value| -> mlua::Result<()> {
            let args: Vec<String> = match cmd {
                Value::String(s) => vec![s.to_str()?.to_owned()],
                Value::Table(t) => lua.from_value(Value::Table(t))?,
                _ => {
                    return Err(mlua::Error::runtime(
                        "idwt.spawn() expects a string or array of strings",
                    ));
                }
            };
            if let Some(ref q) = spawn_q {
                if !args.is_empty() {
                    q.borrow_mut().push(HookCommand::Spawn(args));
                }
            }
            Ok(())
        })?,
    )?;

    let spawn_sh_q = commands.clone();
    idwt.set(
        "spawn_sh",
        lua.create_function(move |_, cmd: String| -> mlua::Result<()> {
            if let Some(ref q) = spawn_sh_q {
                if !cmd.is_empty() {
                    q.borrow_mut().push(HookCommand::SpawnSh(cmd));
                }
            }
            Ok(())
        })?,
    )?;

    let action_q = commands.clone();
    idwt.set(
        "action",
        lua.create_function(move |lua, spec: Value| -> mlua::Result<()> {
            let wrapper = lua.create_table()?;
            wrapper.set("Mod+A", spec.clone())?;
            let parsed_action = match lua.from_value::<crate::Binds>(Value::Table(wrapper)) {
                Ok(mut binds) if binds.0.len() == 1 => match binds.0.remove(0).action {
                    crate::BoundAction::Press(action) => Some(action),
                    _ => None,
                },
                _ => None,
            };

            let action = match parsed_action {
                Some(action) => action,
                None => {
                    let ipc_action: niri_ipc::Action = lua.from_value(spec).map_err(|err| {
                        mlua::Error::runtime(format!("idwt.action(): invalid action: {err}"))
                    })?;
                    crate::Action::from(ipc_action)
                }
            };

            if let Some(ref q) = action_q {
                q.borrow_mut().push(HookCommand::Action(action));
            }
            Ok(())
        })?,
    )?;

    let log_q = commands;
    idwt.set(
        "log",
        lua.create_function(move |_, msg: Value| -> mlua::Result<()> {
            let text = match msg {
                Value::String(s) => s.to_str()?.to_owned(),
                Value::Boolean(b) => b.to_string(),
                Value::Integer(i) => i.to_string(),
                Value::Number(n) => n.to_string(),
                Value::Nil => String::from("nil"),
                other => format!("{other:?}"),
            };
            if let Some(ref q) = log_q {
                q.borrow_mut().push(HookCommand::Log(text));
            }
            Ok(())
        })?,
    )?;

    lua.globals().set("idwt", idwt)?;
    Ok(())
}

fn setup_lua_sandbox(
    path: Option<&Path>,
    includes: Rc<RefCell<Vec<PathBuf>>>,
    commands: Option<Rc<RefCell<Vec<HookCommand>>>>,
) -> Result<(Lua, Arc<AtomicUsize>, Arc<AtomicUsize>), LuaConfigError> {
    let stdlib = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8;
    let lua = Lua::new_with(stdlib, LuaOptions::default())?;
    lua.set_memory_limit(LUA_MEMORY_LIMIT_BYTES)?;

    // Guard against accidental infinite loops freezing the compositor.
    let ticks = Arc::new(AtomicUsize::new(0));
    let max_ticks = Arc::new(AtomicUsize::new(LUA_MAX_TICKS));
    let hook_ticks = Arc::clone(&ticks);
    let hook_max = Arc::clone(&max_ticks);
    lua.set_hook(
        HookTriggers::new().every_nth_instruction(LUA_HOOK_STEP),
        move |_lua, _debug| {
            let limit = hook_max.load(Ordering::Relaxed);
            if hook_ticks.fetch_add(1, Ordering::Relaxed) >= limit {
                Err(mlua::Error::runtime(
                    "Lua config exceeded instruction limit (possible infinite loop)",
                ))
            } else {
                Ok(VmState::Continue)
            }
        },
    )?;

    // Expose minimal safe `os.getenv` for conditional machine configs.
    let os_table = lua.create_table()?;
    os_table.set(
        "getenv",
        lua.create_function(|_, key: String| Ok(std::env::var(key).ok()))?,
    )?;
    lua.globals().set("os", os_table)?;

    // Expose `idwt` runtime API table (no-op during pure config parsing).
    install_idwt_api(&lua, commands)?;

    // Expose sandboxed `require()` that records every loaded file for hot-reload.
    let base_dir = path.and_then(|p| p.parent()).map(Path::to_path_buf);
    let loaded = lua.create_table()?;
    let loading: Rc<RefCell<HashSet<PathBuf>>> = Rc::new(RefCell::new(HashSet::new()));
    let includes_ref = Rc::clone(&includes);

    let require_fn = lua.create_function(move |lua, modname: String| -> mlua::Result<Value> {
        let cached: Value = loaded.get(modname.as_str())?;
        if !matches!(cached, Value::Nil) {
            return Ok(cached);
        }

        let Some(dir) = base_dir.as_deref() else {
            return Err(mlua::Error::runtime(
                "require() is unavailable for in-memory configs",
            ));
        };

        let target = resolve_module_path(dir, &modname)?;
        let canonical = std::fs::canonicalize(&target).unwrap_or_else(|_| target.clone());

        if !loading.borrow_mut().insert(canonical.clone()) {
            return Err(mlua::Error::runtime(format!(
                "circular require detected for \"{modname}\""
            )));
        }

        {
            let mut list = includes_ref.borrow_mut();
            if !list.contains(&target) {
                list.push(target.clone());
            }
        }

        let source = std::fs::read_to_string(&target).map_err(|err| {
            loading.borrow_mut().remove(&canonical);
            mlua::Error::runtime(format!("failed to read {}: {err}", target.display()))
        })?;

        let chunk_name = format!("@{}", target.display());
        let eval_res = lua.load(&source).set_name(chunk_name).eval::<Value>();
        loading.borrow_mut().remove(&canonical);

        let val = eval_res?;
        let stored = if matches!(val, Value::Nil) {
            Value::Boolean(true)
        } else {
            val
        };
        loaded.set(modname.as_str(), stored.clone())?;
        Ok(stored)
    })?;
    lua.globals().set("require", require_fn)?;

    Ok((lua, ticks, max_ticks))
}

fn validate_and_extract_hooks(
    root: &Table,
) -> Result<Option<(Table, HashSet<String>)>, LuaConfigError> {
    let hooks_val: Value = root.get("hooks")?;
    match hooks_val {
        Value::Nil => Ok(None),
        Value::Table(hooks_tbl) => {
            let mut names = HashSet::new();
            for pair in hooks_tbl.pairs::<Value, Value>() {
                let (key, val) = pair?;
                let name = match key {
                    Value::String(s) => s.to_str()?.to_owned(),
                    _ => {
                        return Err(LuaConfigError::new(
                            "hooks table keys must be strings",
                        ));
                    }
                };
                if !VALID_HOOK_NAMES.contains(&name.as_str()) {
                    return Err(LuaConfigError::new(format!(
                        "unknown Lua hook \"{name}\"; valid hooks are: {}",
                        VALID_HOOK_NAMES.join(", ")
                    )));
                }
                if !matches!(val, Value::Function(_)) {
                    return Err(LuaConfigError::new(format!(
                        "Lua hook \"{name}\" must be a function"
                    )));
                }
                names.insert(name);
            }
            root.set("hooks", Value::Nil)?;
            if names.is_empty() {
                Ok(None)
            } else {
                Ok(Some((hooks_tbl, names)))
            }
        }
        _ => Err(LuaConfigError::new(
            "hooks must be a table mapping hook names to functions",
        )),
    }
}

impl LuaHooksRuntime {
    pub fn from_source(source: &LuaHooksSource) -> Result<Self, LuaConfigError> {
        let includes: Rc<RefCell<Vec<PathBuf>>> = Rc::new(RefCell::new(Vec::new()));
        let commands: Rc<RefCell<Vec<HookCommand>>> = Rc::new(RefCell::new(Vec::new()));
        let (lua, ticks, max_ticks) = setup_lua_sandbox(
            source.path.as_deref(),
            includes,
            Some(Rc::clone(&commands)),
        )?;

        let chunk_name = source
            .path
            .as_deref()
            .map(|p| format!("@{}", p.display()))
            .unwrap_or_else(|| "@config.lua".to_string());

        let value: Value = lua.load(&source.text).set_name(chunk_name).eval()?;
        commands.borrow_mut().clear();

        let (hooks_tbl, registered) = match value {
            Value::Table(tbl) => match validate_and_extract_hooks(&tbl)? {
                Some(found) => found,
                None => (lua.create_table()?, HashSet::new()),
            },
            _ => (lua.create_table()?, HashSet::new()),
        };

        lua.globals().set("__idwt_hooks", hooks_tbl)?;
        max_ticks.store(LUA_EVENT_HOOK_MAX_TICKS, Ordering::Relaxed);

        Ok(Self {
            lua,
            ticks,
            commands,
            registered,
        })
    }

    pub fn has_hook(&self, name: &str) -> bool {
        self.registered.contains(name)
    }

    pub fn dispatch<P: Serialize>(
        &self,
        name: &str,
        payload: &P,
    ) -> Result<Vec<HookCommand>, LuaConfigError> {
        if !self.registered.contains(name) {
            return Ok(Vec::new());
        }

        self.ticks.store(0, Ordering::Relaxed);
        self.commands.borrow_mut().clear();

        let hooks_tbl: Table = self.lua.globals().get("__idwt_hooks")?;
        let func: Function = hooks_tbl.get(name)?;
        let arg = self.lua.to_value(payload)?;
        let call_res = func.call::<()>(arg);
        let cmds = std::mem::take(&mut *self.commands.borrow_mut());
        call_res?;
        Ok(cmds)
    }
}

/// Evaluates a Lua config chunk in a sandboxed Lua 5.4 VM and deserializes the returned table.
/// Returns the deserialized value alongside all files loaded via `require()` for hot-reloading.
pub fn eval_lua_config<T: DeserializeOwned>(
    path: Option<&Path>,
    text: &str,
) -> (Result<T, LuaConfigError>, Vec<PathBuf>) {
    let (res, tracked) = eval_lua_config_with_hooks::<T>(path, text);
    (res.map(|(parsed, _)| parsed), tracked)
}

/// Evaluates a Lua config chunk, validating any `hooks` table and reporting whether hooks exist.
pub fn eval_lua_config_with_hooks<T: DeserializeOwned>(
    path: Option<&Path>,
    text: &str,
) -> (Result<(T, bool), LuaConfigError>, Vec<PathBuf>) {
    let includes: Rc<RefCell<Vec<PathBuf>>> = Rc::new(RefCell::new(Vec::new()));
    let res = eval_inner_with_hooks::<T>(path, text, Rc::clone(&includes));
    let tracked = includes.borrow().clone();
    (res, tracked)
}

fn eval_inner_with_hooks<T: DeserializeOwned>(
    path: Option<&Path>,
    text: &str,
    includes: Rc<RefCell<Vec<PathBuf>>>,
) -> Result<(T, bool), LuaConfigError> {
    let (lua, _ticks, _max_ticks) = setup_lua_sandbox(path, Rc::clone(&includes), None)?;

    let chunk_name = path
        .map(|p| format!("@{}", p.display()))
        .unwrap_or_else(|| "@config.lua".to_string());

    let mut value: Value = lua.load(text).set_name(chunk_name).eval()?;
    if matches!(value, Value::Nil) {
        value = Value::Table(lua.create_table()?);
    }

    let has_hooks = if let Value::Table(ref tbl) = value {
        validate_and_extract_hooks(tbl)?.is_some()
    } else {
        false
    };

    let base_dir_for_de = path.and_then(|p| p.parent()).map(Path::to_path_buf);
    let _path_guard = PathContextGuard::enter(base_dir_for_de, Rc::clone(&includes));
    let parsed: T = lua.from_value(value)?;
    Ok((parsed, has_hooks))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::collections::HashMap;

    #[derive(Debug, Default, PartialEq, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    struct SampleConfig {
        prefer_no_csd: bool,
        gaps: u32,
        binds: HashMap<String, String>,
    }

    #[test]
    fn eval_basic_and_loops() {
        let src = r#"
            local binds = {}
            for i = 1, 3 do
                binds["Mod+" .. i] = "ws_" .. i
            end
            return {
                prefer_no_csd = true,
                gaps = 8,
                binds = binds,
            }
        "#;
        let (res, includes) = eval_lua_config::<SampleConfig>(None, src);
        let cfg = res.unwrap();
        assert!(includes.is_empty());
        assert!(cfg.prefer_no_csd);
        assert_eq!(cfg.gaps, 8);
        assert_eq!(cfg.binds.get("Mod+2").map(String::as_str), Some("ws_2"));
    }

    #[test]
    fn eval_empty_returns_default() {
        let (res, _) = eval_lua_config::<SampleConfig>(None, "-- empty config");
        assert_eq!(res.unwrap(), SampleConfig::default());
    }

    #[test]
    fn guards_infinite_loop() {
        let (res, _) = eval_lua_config::<SampleConfig>(None, "while true do end");
        let err = res.unwrap_err().to_string();
        assert!(err.contains("instruction limit"), "unexpected error: {err}");
    }

    #[test]
    fn require_tracks_includes() {
        let dir = std::env::temp_dir().join(format!("idwt_lua_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let theme = dir.join("theme.lua");
        std::fs::write(&theme, "return { gaps = 12 }").unwrap();
        let main_cfg = dir.join("config.lua");
        let src = r#"
            local t = require("theme")
            return { prefer_no_csd = true, gaps = t.gaps }
        "#;

        let (res, includes) = eval_lua_config::<SampleConfig>(Some(&main_cfg), src);
        let _ = std::fs::remove_dir_all(&dir);

        let cfg = res.unwrap();
        assert_eq!(cfg.gaps, 12);
        assert_eq!(includes, vec![theme]);
    }

    #[test]
    fn batch1_modules_from_lua() {
        use crate::animations::{Animations, AnimationsPart};
        use crate::debug::{Debug as DebugCfg, DebugPart};
        use crate::layout::{Layout, LayoutPart, PresetSize};
        use crate::misc::{Environment, ScreenshotPath};
        use crate::utils::MergeWith;
        use crate::workspace::Workspace;

        let (dbg, _) = eval_lua_config::<DebugPart>(
            None,
            r#"return { preview_render = "screen-capture", render_drm_device = "/dev/dri/renderD128" }"#,
        );
        let dbg = DebugCfg::from_part(&dbg.unwrap());
        assert_eq!(
            dbg.render_drm_device.as_deref(),
            Some(Path::new("/dev/dri/renderD128"))
        );

        let (env, _) = eval_lua_config::<Environment>(
            None,
            r#"return { ELECTRON_OZONE_PLATFORM_HINT = "auto", UNSET_ME = false }"#,
        );
        let env = env.unwrap();
        assert_eq!(env.0.len(), 2);

        let (sp, _) = eval_lua_config::<ScreenshotPath>(None, "return false");
        assert_eq!(sp.unwrap().0, None);

        let (anim, _) = eval_lua_config::<AnimationsPart>(
            None,
            r#"return {
                slowdown = 0.8,
                workspace_switch = false,
                window_open = { duration_ms = 120, curve = "ease-out-cubic" },
            }"#,
        );
        let anim = Animations::from_part(&anim.unwrap());
        assert_eq!(anim.slowdown, 0.8);
        assert!(anim.workspace_switch.0.off);

        let (lay, _) = eval_lua_config::<LayoutPart>(
            None,
            r##"return {
                gaps = 10,
                center_focused_column = "on_overflow",
                default_column_display = "tabbed",
                default_column_width = {},
                preset_column_widths = { { proportion = 0.5 }, { fixed = 1200 } },
                focus_ring = { active_color = "#7fc8ff", active_gradient = { from = "#111", to = "#222", ["in"] = "oklch shorter hue" } },
            }"##,
        );
        let lay = Layout::from_part(&lay.unwrap());
        assert_eq!(lay.gaps, 10.0);
        assert_eq!(lay.default_column_width, None);
        assert_eq!(
            lay.preset_column_widths,
            vec![PresetSize::Proportion(0.5), PresetSize::Fixed(1200)]
        );

        let (ws_bad, _) = eval_lua_config::<Workspace>(
            None,
            r#"return { name = "dev", layout = { insert_hint = { off = true } } }"#,
        );
        assert!(ws_bad.is_err());
    }

    #[test]
    fn batch2_modules_from_lua() {
        use crate::input::{
            AccelProfile, ClickMethod, Input, InputPart, ModKey, TrackLayout, WarpMouseToFocusMode,
        };
        use crate::layer_rule::LayerRule;
        use crate::output::Outputs;
        use crate::recent_windows::{RecentWindows, RecentWindowsPart};
        use crate::utils::MergeWith;
        use crate::window_rule::{RelativeTo, VrrRule, WindowRule};

        let (outs, _) = eval_lua_config::<Outputs>(
            None,
            r##"return {
                ["eDP-1"] = {
                    scale = 1.25,
                    transform = "90",
                    mode = "1920x1080@60.000",
                    position = { x = 0, y = 0 },
                    variable_refresh_rate = "on-demand",
                },
            }"##,
        );
        let outs = outs.unwrap();
        assert_eq!(outs.0.len(), 1);
        assert_eq!(outs.0[0].name, "eDP-1");
        assert!(outs.0[0].is_vrr_on_demand());

        let (inp, _) = eval_lua_config::<InputPart>(
            None,
            r##"return {
                mod_key = "Super",
                workspace_auto_back_and_forth = true,
                focus_follows_mouse = { max_scroll_amount = "0%" },
                warp_mouse_to_focus = "center_xy",
                keyboard = {
                    track_layout = "window",
                    xkb = { layout = "us,ara", options = "grp:alt_shift_toggle" },
                },
                touchpad = {
                    tap = true,
                    natural_scroll = true,
                    click_method = "clickfinger",
                    accel_profile = "flat",
                    scroll_factor = { horizontal = 1.5, vertical = 2.0 },
                },
                mouse = {
                    scroll_factor = 1.25,
                },
            }"##,
        );
        let inp = Input::from_part(&inp.unwrap());
        assert_eq!(inp.mod_key, Some(ModKey::Super));
        assert_eq!(inp.keyboard.track_layout, TrackLayout::Window);
        assert_eq!(inp.touchpad.click_method, Some(ClickMethod::Clickfinger));
        assert_eq!(inp.touchpad.accel_profile, Some(AccelProfile::Flat));
        assert_eq!(
            inp.warp_mouse_to_focus.and_then(|w| w.mode),
            Some(WarpMouseToFocusMode::CenterXy)
        );
        assert_eq!(
            inp.mouse.scroll_factor.map(|sf| sf.h_v_factors()),
            Some((1.25, 1.25))
        );

        let (wr, _) = eval_lua_config::<WindowRule>(
            None,
            r##"return {
                match = { app_id = "^kitty$", is_focused = true },
                open_on_output = "eDP-1",
                open_floating = true,
                geometry_corner_radius = 12,
                variable_refresh_rate = "fullscreen-only",
                default_floating_position = { x = 10, y = 20, relative_to = "top_right" },
            }"##,
        );
        let wr = wr.unwrap();
        assert_eq!(wr.matches.len(), 1);
        assert_eq!(wr.open_on_output, vec!["eDP-1"]);
        assert_eq!(wr.variable_refresh_rate, Some(VrrRule::FullscreenOnly));
        assert_eq!(
            wr.default_floating_position.map(|p| p.relative_to),
            Some(RelativeTo::TopRight)
        );

        let (lr, _) = eval_lua_config::<LayerRule>(
            None,
            r##"return {
                match = { namespace = "^waybar$", layer = "top" },
                opacity = 0.9,
                block_out_from = "screencast",
            }"##,
        );
        let lr = lr.unwrap();
        assert_eq!(lr.matches.len(), 1);
        assert_eq!(lr.opacity, Some(0.9));

        let (rw, _) = eval_lua_config::<RecentWindowsPart>(
            None,
            r##"return {
                debounce_ms = 500,
                binds = {
                    ["Mod+Tab"] = "next_window",
                    ["Mod+Shift+Tab"] = { action = "previous_window", scope = "workspace", hotkey_overlay_title = false },
                    ["Alt+Tab"] = { next_window = { filter = "app_id" }, allow_inhibiting = false },
                },
            }"##,
        );
        let rw = RecentWindows::from_part(&rw.unwrap());
        assert_eq!(rw.debounce_ms, 500);
        assert!(rw.binds.len() >= 3);
    }

    #[test]
    fn batch3_binds_and_full_config_from_lua() {
        use crate::{Action, BoundAction, Config, WorkspaceReference};
        use std::time::Duration;

        let src = r##"
            local accent = "#7fc8ff"
            local binds = {
                ["Mod+T"] = { spawn = { "kitty" }, hotkey_overlay_title = "Open Terminal" },
                ["Mod+Q"] = { action = "close_window", hotkey_overlay_title = false },
                ["Mod+M"] = "consume_window_into_column",
                ["Mod+F"] = "expand_column_to_available_width",
                ["Mod+Shift+E"] = { quit = { skip_confirmation = true }, allow_inhibiting = false },
                ["Mod+Minus"] = { set_column_width = "-10%" },
                ["Mod+WheelScrollDown"] = { action = "focus_workspace_down", cooldown_ms = 150 },
                ["Super+Alt+S"] = { spawn_sh = "pkill orca || exec orca", allow_when_locked = true },
                ["Mod+Escape"] = { action = "toggle_keyboard_shortcuts_inhibit", allow_inhibiting = true },
                ["Mod"] = { release = "toggle_overview" },
                ["Mod+A"] = { press = "close_window", release = "toggle_overview", key_repeat = false, pass_through = true },
            }

            for i = 1, 5 do
                binds["Mod+" .. i] = { focus_workspace = i }
                binds["Mod+Shift+" .. i] = { move_column_to_workspace = { reference = i, focus = false } }
            end

            return {
                prefer_no_csd = true,
                screenshot_path = false,
                spawn_at_startup = { { "waybar" }, "mako" },
                spawn_sh_at_startup = { "echo hello" },
                environment = {
                    ELECTRON_OZONE_PLATFORM_HINT = "auto",
                    DISPLAY = false,
                },
                debug = {
                    render_drm_device = "/dev/dri/by-path/pci-0000:00:02.0-render",
                },
                layout = {
                    gaps = 8,
                    border = { width = 2, active_color = accent },
                },
                outputs = {
                    ["eDP-1"] = { scale = 1.0, mode = "1920x1080@60" },
                },
                workspaces = {
                    { name = "main", open_on_output = "eDP-1" },
                    "web",
                },
                switch_events = {
                    lid_close = { spawn = { "swaylock" } },
                },
                recent_windows = {
                    binds = {
                        ["Mod+Tab"] = "next_window",
                        ["Alt+Tab"] = "next_window",
                    },
                },
                binds = binds,
            }
        "##;

        let cfg = Config::parse_lua_mem(src).unwrap();
        assert!(cfg.prefer_no_csd);
        assert_eq!(cfg.screenshot_path.0, None);
        assert_eq!(cfg.spawn_at_startup.len(), 2);
        assert_eq!(cfg.spawn_sh_at_startup.len(), 1);
        assert!(!cfg.layout.border.off); // border table without on/off defaults to on
        assert_eq!(cfg.layout.gaps, 8.0);
        assert_eq!(cfg.outputs.0.len(), 1);
        assert_eq!(cfg.workspaces.len(), 2);
        assert_eq!(cfg.recent_windows.binds.len(), 2);
        assert_eq!(cfg.binds.0.len(), 21);

        // Verify specific bind semantics
        let find_bind = |k: &str| {
            let parsed_key = k.parse::<crate::Key>().unwrap();
            cfg.binds.0.iter().find(|b| b.key == parsed_key).unwrap()
        };

        assert_eq!(
            find_bind("Mod+WheelScrollDown").cooldown,
            Some(Duration::from_millis(150))
        );
        assert!(!find_bind("Mod+Escape").allow_inhibiting); // always uninhibitable
        assert_eq!(find_bind("Mod+Q").hotkey_overlay_title, Some(None));
        assert!(matches!(
            find_bind("Mod").action,
            BoundAction::Release(Action::ToggleOverview)
        ));
        assert!(!find_bind("Mod").repeat);
        assert!(matches!(
            find_bind("Mod+A").action,
            BoundAction::Both {
                press: Action::CloseWindow,
                release: Action::ToggleOverview,
            }
        ));
        assert_eq!(find_bind("Mod+A").pass_through, Some(true));
        assert!(matches!(
            find_bind("Mod+3").action,
            BoundAction::Press(Action::FocusWorkspace(WorkspaceReference::Index(3), false))
        ));

        // Error checks
        assert!(Config::parse_lua_mem(
            r#"return { binds = { ["Mod+MouseLeft"] = { action = "close_window", pass_through = true } } }"#
        )
        .is_err());
        assert!(Config::parse_lua_mem(
            r#"return { binds = { ["Mod+WheelScrollDown"] = { release = "toggle_overview" } } }"#
        )
        .is_err());
        assert!(Config::parse_lua_mem(
            r#"return { binds = { ["Mod+Q"] = { release = "close_window", key_repeat = true } } }"#
        )
        .is_err());
        assert!(Config::parse_lua_mem(
            r#"return { binds = { ["Mod+Q"] = { action = "close_window", allow_when_locked = true } } }"#
        )
        .is_err());
        assert!(Config::parse_lua_mem(
            r#"return { workspaces = { "Dev", "dev" } }"#
        )
        .is_err());
    }

    #[test]
    fn eval_lua_hooks_and_dispatch() {
        use crate::{Action, Config, WorkspaceReference};

        let src = r#"
            return {
                hooks = {
                    on_window_open = function(win)
                        idwt.log("opened:" .. (win.app_id or "none"))
                        idwt.spawn({ "notify-send", "Opened", win.title or "" })
                        idwt.spawn_sh("echo hi")
                        idwt.action("toggle_window_pinned")
                        idwt.action({ focus_workspace = 2 })
                        idwt.action({ ToggleWindowPinned = { id = win.id } })
                    end,
                    on_overview_toggle = function(ev)
                        while true do end
                    end,
                },
            }
        "#;

        let cfg = Config::parse_lua_mem(src).unwrap();
        let hooks_src = cfg.hooks_source.as_ref().expect("hooks_source should be set");
        let rt = LuaHooksRuntime::from_source(hooks_src).unwrap();
        assert!(rt.has_hook("on_window_open"));
        assert!(!rt.has_hook("on_window_close"));

        #[derive(Serialize)]
        struct FakeWin<'a> {
            id: u64,
            app_id: &'a str,
            title: &'a str,
        }

        let cmds = rt
            .dispatch(
                "on_window_open",
                &FakeWin {
                    id: 42,
                    app_id: "kitty",
                    title: "Terminal",
                },
            )
            .unwrap();
        assert_eq!(cmds.len(), 6);
        assert_eq!(cmds[0], HookCommand::Log(String::from("opened:kitty")));
        assert_eq!(
            cmds[1],
            HookCommand::Spawn(vec![
                String::from("notify-send"),
                String::from("Opened"),
                String::from("Terminal"),
            ])
        );
        assert_eq!(cmds[2], HookCommand::SpawnSh(String::from("echo hi")));
        assert_eq!(cmds[3], HookCommand::Action(Action::ToggleWindowPinned));
        assert_eq!(
            cmds[4],
            HookCommand::Action(Action::FocusWorkspace(WorkspaceReference::Index(2), false))
        );
        assert_eq!(cmds[5], HookCommand::Action(Action::ToggleWindowPinnedById(42)));

        // Infinite loop in a hook must be caught cleanly by the instruction limit.
        let loop_err = rt.dispatch("on_overview_toggle", &true).unwrap_err();
        assert!(loop_err.to_string().contains("instruction limit"));

        // Unknown hook names and non-function hook values must fail config validation.
        assert!(Config::parse_lua_mem(
            r#"return { hooks = { on_unknown_event = function() end } }"#
        )
        .is_err());
        assert!(Config::parse_lua_mem(
            r#"return { hooks = { on_window_open = "not_a_fn" } }"#
        )
        .is_err());
    }
}
