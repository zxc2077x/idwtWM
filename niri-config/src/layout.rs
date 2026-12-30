use niri_ipc::{ColumnDisplay, SizeChange};
use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::appearance::{
    Border, FocusRing, InsertHint, Shadow, TabIndicator, DEFAULT_BACKGROUND_COLOR,
};
use crate::utils::{Flag, MergeWith};
use crate::{BorderRule, Color, FloatOrInt, InsertHintPart, ShadowRule, TabIndicatorPart};

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub focus_ring: FocusRing,
    pub border: Border,
    pub shadow: Shadow,
    pub tab_indicator: TabIndicator,
    pub insert_hint: InsertHint,
    pub preset_column_widths: Vec<PresetSize>,
    pub default_column_width: Option<PresetSize>,
    pub preset_window_heights: Vec<PresetSize>,
    pub center_focused_column: CenterFocusedColumn,
    pub always_center_single_column: bool,
    pub empty_workspace_above_first: bool,
    pub default_column_display: ColumnDisplay,
    pub gaps: f64,
    pub struts: Struts,
    pub background_color: Color,
    pub fullscreen_backdrop_color: Color,
    pub inactive_dim: f64,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            focus_ring: FocusRing::default(),
            border: Border::default(),
            shadow: Shadow::default(),
            tab_indicator: TabIndicator::default(),
            insert_hint: InsertHint::default(),
            preset_column_widths: vec![
                PresetSize::Proportion(1. / 3.),
                PresetSize::Proportion(0.5),
                PresetSize::Proportion(2. / 3.),
            ],
            default_column_width: Some(PresetSize::Proportion(0.5)),
            center_focused_column: CenterFocusedColumn::Never,
            always_center_single_column: false,
            empty_workspace_above_first: false,
            default_column_display: ColumnDisplay::Normal,
            gaps: 16.,
            struts: Struts::default(),
            preset_window_heights: vec![
                PresetSize::Proportion(1. / 3.),
                PresetSize::Proportion(0.5),
                PresetSize::Proportion(2. / 3.),
            ],
            background_color: DEFAULT_BACKGROUND_COLOR,
            fullscreen_backdrop_color: Color::from_array_unpremul([0., 0., 0., 1.]),
            inactive_dim: 0.15,
        }
    }
}

impl MergeWith<LayoutPart> for Layout {
    fn merge_with(&mut self, part: &LayoutPart) {
        merge!(
            (self, part),
            focus_ring,
            border,
            shadow,
            tab_indicator,
            insert_hint,
            always_center_single_column,
            empty_workspace_above_first,
            gaps,
            inactive_dim,
        );

        merge_clone!(
            (self, part),
            preset_column_widths,
            preset_window_heights,
            center_focused_column,
            default_column_display,
            struts,
            background_color,
            fullscreen_backdrop_color,
        );

        if let Some(x) = part.default_column_width {
            self.default_column_width = x.0;
        }

        if self.preset_column_widths.is_empty() {
            self.preset_column_widths = Layout::default().preset_column_widths;
        }

        if self.preset_window_heights.is_empty() {
            self.preset_window_heights = Layout::default().preset_window_heights;
        }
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
pub struct LayoutPart {
    pub focus_ring: Option<BorderRule>,
    pub border: Option<BorderRule>,
    pub shadow: Option<ShadowRule>,
    pub tab_indicator: Option<TabIndicatorPart>,
    pub insert_hint: Option<InsertHintPart>,
    pub preset_column_widths: Option<Vec<PresetSize>>,
    pub default_column_width: Option<DefaultPresetSize>,
    pub preset_window_heights: Option<Vec<PresetSize>>,
    pub center_focused_column: Option<CenterFocusedColumn>,
    pub always_center_single_column: Option<Flag>,
    pub empty_workspace_above_first: Option<Flag>,
    #[serde(default, deserialize_with = "deserialize_opt_column_display")]
    pub default_column_display: Option<ColumnDisplay>,
    pub gaps: Option<FloatOrInt<0, 65535>>,
    pub struts: Option<Struts>,
    pub background_color: Option<Color>,
    pub fullscreen_backdrop_color: Option<Color>,
    pub inactive_dim: Option<FloatOrInt<0, 1>>,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum PresetSize {
    Proportion(f64),
    Fixed(i32),
}

impl From<PresetSize> for SizeChange {
    fn from(value: PresetSize) -> Self {
        match value {
            PresetSize::Proportion(prop) => SizeChange::SetProportion(prop * 100.),
            PresetSize::Fixed(fixed) => SizeChange::SetFixed(fixed),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DefaultPresetSize(pub Option<PresetSize>);

#[derive(Deserialize, Debug, Default, Clone, Copy, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Struts {
    pub left: FloatOrInt<-65535, 65535>,
    pub right: FloatOrInt<-65535, 65535>,
    pub top: FloatOrInt<-65535, 65535>,
    pub bottom: FloatOrInt<-65535, 65535>,
}

#[derive(Deserialize, Debug, Default, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum CenterFocusedColumn {
    /// Focusing a column will not center the column.
    #[default]
    Never,
    /// The focused column will always be centered.
    Always,
    /// Focusing a column will center it if it doesn't fit on the screen together with the
    /// previously focused column.
    #[serde(alias = "on-overflow")]
    OnOverflow,
}

impl<'de> Deserialize<'de> for DefaultPresetSize {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct DefaultPresetSizeVisitor;

        impl<'de> Visitor<'de> for DefaultPresetSizeVisitor {
            type Value = DefaultPresetSize;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("false, {}, { proportion = ... }, or { fixed = ... }")
            }

            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                if !v {
                    Ok(DefaultPresetSize(None))
                } else {
                    Err(E::custom("expected false, {}, or a preset size table"))
                }
            }

            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(DefaultPresetSize(None))
            }

            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(DefaultPresetSize(None))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                if seq.next_element::<serde::de::IgnoredAny>()?.is_none() {
                    Ok(DefaultPresetSize(None))
                } else {
                    Err(de::Error::custom(
                        "expected empty table {}, { proportion = ... }, or { fixed = ... }",
                    ))
                }
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let Some(key) = map.next_key::<String>()? else {
                    return Ok(DefaultPresetSize(None));
                };
                let size = match key.as_str() {
                    "proportion" => PresetSize::Proportion(map.next_value()?),
                    "fixed" => PresetSize::Fixed(map.next_value()?),
                    other => {
                        return Err(de::Error::unknown_field(other, &["proportion", "fixed"]));
                    }
                };
                if let Some(extra) = map.next_key::<String>()? {
                    return Err(de::Error::custom(format!(
                        "unexpected extra field `{extra}` in default_column_width"
                    )));
                }
                Ok(DefaultPresetSize(Some(size)))
            }
        }

        deserializer.deserialize_any(DefaultPresetSizeVisitor)
    }
}
