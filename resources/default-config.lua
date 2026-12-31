-- idwt configuration (Lua 5.4)
-- You can split your config into modules inside ~/.config/idwt/ and load them with require("...").
-- Any required module is automatically watched for hot-reload.

local binds = {
    -- Hotkey overlay
    ["Mod+Shift+Slash"] = "show_hotkey_overlay",

    -- Applications & lockscreen
    ["Mod+Return"]       = { spawn = { "kitty" }, hotkey_overlay_title = "Open a Terminal: kitty" },
    ["Mod+Space"]       = { spawn = { "fuzzel" }, hotkey_overlay_title = "Run an Application: fuzzel" },
    ["Mod+E"]       = { spawn_sh = "xdg-open ~", hotkey_overlay_title = "Open File Manager" },
    ["Super+Alt+L"] = { spawn = { "swaylock" }, hotkey_overlay_title = "Lock the Screen: swaylock" },
    ["Super+Alt+S"] = { spawn_sh = "pkill orca || exec orca", allow_when_locked = true, hotkey_overlay_title = false },

    -- PipeWire & WirePlumber volume keys
    ["XF86AudioRaiseVolume"] = { spawn_sh = "wpctl set-volume @DEFAULT_AUDIO_SINK@ 0.1+ -l 1.0", allow_when_locked = true },
    ["XF86AudioLowerVolume"] = { spawn_sh = "wpctl set-volume @DEFAULT_AUDIO_SINK@ 0.1-", allow_when_locked = true },
    ["XF86AudioMute"]        = { spawn_sh = "wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle", allow_when_locked = true },
    ["XF86AudioMicMute"]     = { spawn_sh = "wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle", allow_when_locked = true },

    -- Media keys (MPRIS / playerctl)
    ["XF86AudioPlay"]  = { spawn_sh = "playerctl play-pause", allow_when_locked = true },
    ["XF86AudioPause"] = { spawn_sh = "playerctl play-pause", allow_when_locked = true },
    ["XF86AudioStop"]  = { spawn_sh = "playerctl stop", allow_when_locked = true },
    ["XF86AudioPrev"]  = { spawn_sh = "playerctl previous", allow_when_locked = true },
    ["XF86AudioNext"]  = { spawn_sh = "playerctl next", allow_when_locked = true },

    -- Brightness keys (brightnessctl)
    ["XF86MonBrightnessUp"]   = { spawn = { "brightnessctl", "--class=backlight", "set", "+10%" }, allow_when_locked = true },
    ["XF86MonBrightnessDown"] = { spawn = { "brightnessctl", "--class=backlight", "set", "10%-" }, allow_when_locked = true },

    -- Touchpad toggle
    ["XF86TouchpadToggle"] = { action = "toggle_touchpad", key_repeat = false },

    -- Overview
    ["Mod+O"] = { action = "toggle_overview", key_repeat = false },

    -- Close windows
    ["Mod+Q"]  = { action = "close_window", key_repeat = false },
    ["Alt+F4"] = { action = "close_window", key_repeat = false },

    -- Focus navigation
    ["Mod+Left"]  = "focus_column_left",
    ["Mod+Down"]  = "focus_window_down",
    ["Mod+Up"]    = "focus_window_up",
    ["Mod+Right"] = "focus_column_right",
    ["Mod+H"]     = "focus_column_left",
    ["Mod+J"]     = "focus_window_down",
    ["Mod+K"]     = "focus_window_up",
    ["Mod+L"]     = "focus_column_right",

    -- Move windows / rows
    ["Mod+Ctrl+Left"]  = "move_column_left",
    ["Mod+Ctrl+Down"]  = "move_window_down",
    ["Mod+Ctrl+Up"]    = "move_window_up",
    ["Mod+Ctrl+Right"] = "move_column_right",
    ["Mod+Ctrl+H"]     = "move_column_left",
    ["Mod+Ctrl+J"]     = "move_window_down",
    ["Mod+Ctrl+K"]     = "move_window_up",
    ["Mod+Ctrl+L"]     = "move_column_right",

    ["Mod+Home"]      = "focus_column_first",
    ["Mod+End"]       = "focus_column_last",
    ["Mod+Ctrl+Home"] = "move_column_to_first",
    ["Mod+Ctrl+End"]  = "move_column_to_last",

    -- Monitors
    ["Mod+Shift+Left"]  = "focus_monitor_left",
    ["Mod+Shift+Down"]  = "focus_monitor_down",
    ["Mod+Shift+Up"]    = "focus_monitor_up",
    ["Mod+Shift+Right"] = "focus_monitor_right",
    ["Mod+Shift+H"]     = "focus_monitor_left",
    ["Mod+Shift+J"]     = "focus_monitor_down",
    ["Mod+Shift+K"]     = "focus_monitor_up",
    ["Mod+Shift+L"]     = "focus_monitor_right",

    ["Mod+Shift+Ctrl+Left"]  = "move_column_to_monitor_left",
    ["Mod+Shift+Ctrl+Down"]  = "move_column_to_monitor_down",
    ["Mod+Shift+Ctrl+Up"]    = "move_column_to_monitor_up",
    ["Mod+Shift+Ctrl+Right"] = "move_column_to_monitor_right",
    ["Mod+Shift+Ctrl+H"]     = "move_column_to_monitor_left",
    ["Mod+Shift+Ctrl+J"]     = "move_column_to_monitor_down",
    ["Mod+Shift+Ctrl+K"]     = "move_column_to_monitor_up",
    ["Mod+Shift+Ctrl+L"]     = "move_column_to_monitor_right",

    -- Workspaces
    ["Mod+Page_Down"]            = "focus_workspace_down",
    ["Mod+Page_Up"]              = "focus_workspace_up",
    ["Mod+U"]                    = "focus_workspace_down",
    ["Mod+I"]                    = "focus_workspace_up",
    ["Mod+Ctrl+Page_Down"]       = "move_column_to_workspace_down",
    ["Mod+Ctrl+Page_Up"]         = "move_column_to_workspace_up",
    ["Mod+Ctrl+U"]               = "move_column_to_workspace_down",
    ["Mod+Ctrl+I"]               = "move_column_to_workspace_up",
    ["Mod+Ctrl+Shift+Page_Down"] = "move_column_to_new_workspace_below",
    ["Mod+Ctrl+Shift+Page_Up"]   = "move_column_to_new_workspace_above",
    ["Mod+Ctrl+Shift+U"]         = "move_column_to_new_workspace_below",
    ["Mod+Ctrl+Shift+I"]         = "move_column_to_new_workspace_above",
    ["Mod+Shift+Page_Down"]      = "move_workspace_down",
    ["Mod+Shift+Page_Up"]        = "move_workspace_up",
    ["Mod+Shift+U"]              = "move_workspace_down",
    ["Mod+Shift+I"]              = "move_workspace_up",

    ["Super+Shift+Alt+Left"]  = "move_workspace_to_monitor_left",
    ["Super+Shift+Alt+Down"]  = "move_workspace_to_monitor_down",
    ["Super+Shift+Alt+Up"]    = "move_workspace_to_monitor_up",
    ["Super+Shift+Alt+Right"] = "move_workspace_to_monitor_right",
    ["Super+Shift+Alt+H"]     = "move_workspace_to_monitor_left",
    ["Super+Shift+Alt+J"]     = "move_workspace_to_monitor_down",
    ["Super+Shift+Alt+K"]     = "move_workspace_to_monitor_up",
    ["Super+Shift+Alt+L"]     = "move_workspace_to_monitor_right",

    -- Mouse wheel navigation
    ["Mod+WheelScrollDown"]            = { action = "focus_window_down", cooldown_ms = 150 },
    ["Mod+WheelScrollUp"]              = { action = "focus_window_up", cooldown_ms = 150 },
    ["Mod+Ctrl+WheelScrollDown"]       = { action = "move_window_down", cooldown_ms = 150 },
    ["Mod+Ctrl+WheelScrollUp"]         = { action = "move_window_up", cooldown_ms = 150 },
    ["Mod+WheelScrollRight"]           = "focus_column_right",
    ["Mod+WheelScrollLeft"]            = "focus_column_left",
    ["Mod+Ctrl+WheelScrollRight"]      = "move_column_right",
    ["Mod+Ctrl+WheelScrollLeft"]       = "move_column_left",
    ["Mod+Shift+WheelScrollDown"]      = "focus_column_right",
    ["Mod+Shift+WheelScrollUp"]        = "focus_column_left",
    ["Mod+Ctrl+Shift+WheelScrollDown"] = "move_column_right",
    ["Mod+Ctrl+Shift+WheelScrollUp"]   = "move_column_left",

    -- Row merge / expel & sizing
    ["Mod+BracketLeft"]  = "consume_or_expel_window_left",
    ["Mod+BracketRight"] = "consume_or_expel_window_right",
    ["Mod+Comma"]        = "consume_window_into_column",
    ["Mod+Period"]       = "expel_window_from_column",

    ["Mod+R"]            = "switch_preset_column_width",
    ["Mod+Shift+R"]      = "switch_preset_column_width_back",
    ["Mod+Ctrl+Shift+R"] = "switch_preset_window_height",
    ["Mod+Ctrl+R"]       = "reset_window_height",

    ["Mod+F"]       = "maximize_column",
    ["Mod+Shift+F"] = "fullscreen_window",
    ["Mod+M"]       = "consume_window_into_column",
    ["Mod+Shift+M"] = "maximize_window_to_edges",
    ["Mod+Ctrl+F"]  = "expand_column_to_available_width",

    ["Mod+C"]      = "center_column",
    ["Mod+Ctrl+C"] = "center_visible_columns",

    ["Mod+Minus"]       = { set_column_width = "-10%" },
    ["Mod+Equal"]       = { set_column_width = "+10%" },
    ["Mod+Shift+Minus"] = { set_window_height = "-10%" },
    ["Mod+Shift+Equal"] = { set_window_height = "+10%" },

    -- Floating & tabbed display
    ["Mod+V"]       = "toggle_window_floating",
    ["Mod+Alt+P"] = "toggle_window_pinned",
    ["Mod+Shift+S"] = "move_window_to_scratchpad",
    ["Mod+S"]       = "toggle_scratchpad",
    ["Mod+Shift+V"] = "switch_focus_between_floating_and_tiling",
    ["Mod+W"]       = "toggle_column_tabbed_display",

    -- Screenshots
    ["Print"]      = "screenshot",
    ["Ctrl+Print"] = "screenshot_screen",
    ["Alt+Print"]  = "screenshot_window",

    -- Dynamic screencast target
    ["Super+Alt+M"] = "set_dynamic_cast_monitor",
    ["Super+Alt+W"] = "set_dynamic_cast_window",
    ["Super+Alt+C"] = "clear_dynamic_cast_target",

    -- Escape hatch for shortcut inhibitors
    ["Mod+Escape"] = { action = "toggle_keyboard_shortcuts_inhibit", allow_inhibiting = false },

    -- Layer-shell panel focus
    ["Ctrl+Alt+Tab"]       = "focus_panel_next",
    ["Ctrl+Alt+Shift+Tab"] = "focus_panel_previous",

    -- Session & monitors power
    ["Mod+Shift+E"]     = "quit",
    ["Ctrl+Alt+Delete"] = "quit",
    ["Mod+Shift+P"]     = "power_off_monitors",
}

-- Generate workspace 1..9 binds programmatically
for i = 1, 9 do
    binds["Mod+" .. i] = { focus_workspace = i }
    binds["Mod+Ctrl+" .. i] = { move_column_to_workspace = i }
end

return {
    prefer_no_csd = true,
    screenshot_path = "~/Pictures/Screenshots/Screenshot from %Y-%m-%d %H-%M-%S.png",

    hotkey_overlay = {
        skip_at_startup = true,
    },

    input = {
        keyboard = {
            xkb = {},
            numlock = true,
        },
        touchpad = {
            tap = true,
            natural_scroll = true,
        },
        mouse = {},
        trackpoint = {},
    },

    layout = {
        gaps = 16,
        inactive_dim = 0.15,
        center_focused_column = "never",
        preset_column_widths = {
            { proportion = 0.33333 },
            { proportion = 0.5 },
            { proportion = 0.66667 },
        },
        default_column_width = { proportion = 0.5 },
        focus_ring = {
            width = 4,
            active_color = "#7fc8ff",
            inactive_color = "#505050",
        },
        border = {
            off = true,
            width = 4,
            active_color = "#ffc87f",
            inactive_color = "#505050",
            urgent_color = "#9b0000",
        },
        shadow = {
            softness = 30,
            spread = 5,
            offset = { x = 0, y = 5 },
            color = "#0007",
        },
        struts = {},
    },

    animations = {},

    window_rules = {
        {
            match = { app_id = [[^org\.wezfurlong\.wezterm$]] },
            default_column_width = {},
        },
        {
            match = { app_id = [[firefox$]], title = [[^Picture-in-Picture$]] },
            open_floating = true,
            open_pinned = true,
        },
    },

    environment = {
        ELECTRON_OZONE_PLATFORM_HINT = "auto",
    },

    recent_windows = {
        binds = {
            ["Mod+Tab"]       = "next_window",
            ["Mod+Shift+Tab"] = "previous_window",
            ["Alt+Tab"]       = "next_window",
            ["Alt+Shift+Tab"] = "previous_window",
        },
    },

    -- Optional Lua event hooks (uncomment to automate actions on compositor events).
    -- Supported hooks: on_window_open, on_window_change, on_window_close, on_window_focus,
    -- on_workspace_switch, on_overview_toggle, on_config_reload, on_screenshot,
    -- on_keyboard_layout, on_touchpad_toggle.
    -- hooks = {
    --     on_window_open = function(win)
    --         idwt.log("Opened: " .. (win.app_id or "unknown"))
    --     end,
    --     on_workspace_switch = function(ws)
    --         idwt.log("Switched to workspace #" .. tostring(ws.idx))
    --     end,
    -- },

    binds = binds,
}
