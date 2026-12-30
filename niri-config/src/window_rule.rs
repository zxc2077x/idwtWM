use niri_ipc::ColumnDisplay;
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::appearance::{
    BackgroundEffect, BackgroundEffectRule, BlockOutFrom, BorderRule, CornerRadius, ShadowRule,
    TabIndicatorRule,
};
use crate::layout::DefaultPresetSize;
use crate::utils::{MergeWith, RegexEq};
use crate::FloatOrInt;

fn deserialize_match_list<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Match>, D::Error> {
    struct MatchListVisitor;

    impl<'de> Visitor<'de> for MatchListVisitor {
        type Value = Vec<Match>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a match table or a list of match tables")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut rv = Vec::new();
            while let Some(item) = seq.next_element::<Match>()? {
                rv.push(item);
            }
            Ok(rv)
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
            let one = Match::deserialize(de::value::MapAccessDeserializer::new(map))?;
            Ok(vec![one])
        }
    }

    deserializer.deserialize_any(MatchListVisitor)
}

fn deserialize_string_or_vec<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(String),
        Many(Vec<String>),
    }

    match OneOrMany::deserialize(deserializer)? {
        OneOrMany::One(s) => Ok(vec![s]),
        OneOrMany::Many(v) => Ok(v),
    }
}

fn deserialize_opt_column_display<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ColumnDisplay>, D::Error> {
    let opt = Option::<String>::deserialize(deserializer)?;
    opt.map(|s| s.parse::<ColumnDisplay>().map_err(de::Error::custom))
        .transpose()
}

#[derive(Deserialize, Debug, Default, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct WindowRule {
    #[serde(default, alias = "match", deserialize_with = "deserialize_match_list")]
    pub matches: Vec<Match>,
    #[serde(default, alias = "exclude", deserialize_with = "deserialize_match_list")]
    pub excludes: Vec<Match>,

    // Rules applied at initial configure.
    pub default_column_width: Option<DefaultPresetSize>,
    pub default_window_height: Option<DefaultPresetSize>,
    #[serde(default, deserialize_with = "deserialize_string_or_vec")]
    pub open_on_output: Vec<String>,
    pub open_on_workspace: Option<String>,
    pub open_maximized: Option<bool>,
    pub open_maximized_to_edges: Option<bool>,
    pub open_fullscreen: Option<bool>,
    pub open_floating: Option<bool>,
    pub open_pinned: Option<bool>,
    pub open_focused: Option<bool>,
    pub on_xdg_activate: Option<OnXdgActivate>,
    pub grab_mouse_when_focused: Option<bool>,

    // Rules applied dynamically.
    pub min_width: Option<u16>,
    pub min_height: Option<u16>,
    pub max_width: Option<u16>,
    pub max_height: Option<u16>,

    pub focus_ring: BorderRule,
    pub border: BorderRule,
    pub shadow: ShadowRule,
    pub tab_indicator: TabIndicatorRule,
    pub draw_border_with_background: Option<bool>,
    pub opacity: Option<f32>,
    pub geometry_corner_radius: Option<CornerRadius>,
    pub clip_to_geometry: Option<bool>,
    pub baba_is_float: Option<bool>,
    pub block_out_from: Option<BlockOutFrom>,
    pub variable_refresh_rate: Option<VrrRule>,
    #[serde(default, deserialize_with = "deserialize_opt_column_display")]
    pub default_column_display: Option<ColumnDisplay>,
    pub default_floating_position: Option<FloatingPosition>,
    pub scroll_factor: Option<FloatOrInt<0, 100>>,
    pub pinch_sensitivity: Option<FloatOrInt<0, 100>>,
    pub tiled_state: Option<bool>,
    pub offscreen_fps: Option<FloatOrInt<0, 30>>,
    pub background_effect: BackgroundEffectRule,
    pub popups: PopupsRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VrrRule {
    /// No effect on VRR.
    Off,
    /// Enable VRR when the window is visible.
    On,
    /// Enable VRR when the window is the current fullscreen window.
    FullscreenOnly,
}

/// Rules for popup surfaces.
#[derive(Deserialize, Debug, Default, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct PopupsRule {
    pub opacity: Option<f32>,
    pub geometry_corner_radius: Option<CornerRadius>,
    pub background_effect: BackgroundEffectRule,
}

/// Resolved popup-specific rules.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ResolvedPopupsRules {
    /// Extra opacity to draw popups with.
    pub opacity: Option<f32>,

    /// Corner radius to assume the popups have.
    pub geometry_corner_radius: Option<CornerRadius>,

    /// Background effect configuration for popups.
    pub background_effect: BackgroundEffect,
}

impl MergeWith<PopupsRule> for ResolvedPopupsRules {
    fn merge_with(&mut self, part: &PopupsRule) {
        if let Some(x) = part.opacity {
            self.opacity = Some(x);
        }
        if let Some(x) = part.geometry_corner_radius {
            self.geometry_corner_radius = Some(x);
        }
        self.background_effect.merge_with(&part.background_effect);
    }
}

#[derive(Deserialize, Debug, Default, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Match {
    pub app_id: Option<RegexEq>,
    pub title: Option<RegexEq>,
    pub is_active: Option<bool>,
    pub is_focused: Option<bool>,
    pub is_active_in_column: Option<bool>,
    pub is_floating: Option<bool>,
    pub is_pinned: Option<bool>,
    pub is_window_cast_target: Option<bool>,
    pub is_urgent: Option<bool>,
    pub at_startup: Option<bool>,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FloatingPosition {
    pub x: FloatOrInt<-65535, 65535>,
    pub y: FloatOrInt<-65535, 65535>,
    #[serde(default)]
    pub relative_to: RelativeTo,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OnXdgActivate {
    Ignore,
    #[serde(alias = "set-urgent")]
    SetUrgent,
    Focus,
}

#[derive(Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RelativeTo {
    #[default]
    #[serde(alias = "top-left")]
    TopLeft,
    #[serde(alias = "top-right")]
    TopRight,
    #[serde(alias = "bottom-left")]
    BottomLeft,
    #[serde(alias = "bottom-right")]
    BottomRight,
    Top,
    Bottom,
    Left,
    Right,
}

impl<'de> Deserialize<'de> for VrrRule {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum VrrRuleDe {
            Bool(bool),
            Str(String),
        }

        const ERROR: &str = "expected `true`, `\"fullscreen-only\"`, or `false`";
        match VrrRuleDe::deserialize(deserializer)? {
            VrrRuleDe::Bool(b) => Ok(if b { VrrRule::On } else { VrrRule::Off }),
            VrrRuleDe::Str(s) => match s.as_str() {
                "true" | "on" => Ok(VrrRule::On),
                "false" | "off" => Ok(VrrRule::Off),
                "fullscreen-only" | "fullscreen_only" => Ok(VrrRule::FullscreenOnly),
                _ => Err(de::Error::custom(ERROR)),
            },
        }
    }
}
