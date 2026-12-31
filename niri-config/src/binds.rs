use std::str::FromStr;
use std::time::Duration;

use bitflags::bitflags;
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use miette::miette;
use niri_ipc::{
    ColumnDisplay, LayoutSwitchTarget, PositionChange, SizeChange, WorkspaceReferenceArg,
};
use smithay::input::keyboard::keysyms::KEY_NoSymbol;
use smithay::input::keyboard::xkb::{keysym_from_name, KEYSYM_CASE_INSENSITIVE, KEYSYM_NO_FLAGS};
use smithay::input::keyboard::Keysym;
use tracing::warn;

use crate::input::ModKey;
use crate::recent_windows::{MruDirection, MruFilter, MruScope};
use crate::utils::MergeWith;

#[derive(Debug, Default, PartialEq)]
pub struct Binds(pub Vec<Bind>);

#[derive(Debug, Clone, PartialEq)]
pub struct Bind {
    pub key: Key,
    pub action: BoundAction,
    pub repeat: bool,
    pub pass_through: Option<bool>,
    pub cooldown: Option<Duration>,
    pub allow_when_locked: bool,
    pub allow_inhibiting: bool,
    pub hotkey_overlay_title: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BoundAction {
    Press(Action),
    Release(Action),
    Both { press: Action, release: Action },
}

impl Bind {
    pub fn has_press(&self) -> bool {
        matches!(
            self.action,
            BoundAction::Press(_) | BoundAction::Both { .. }
        )
    }

    pub fn has_release(&self) -> bool {
        matches!(
            self.action,
            BoundAction::Release(_) | BoundAction::Both { .. }
        )
    }

    pub fn press_action(&self) -> Option<&Action> {
        match &self.action {
            BoundAction::Press(action) => Some(action),
            BoundAction::Both { press, .. } => Some(press),
            BoundAction::Release(_) => None,
        }
    }

    pub fn release_action(&self) -> Option<&Action> {
        match &self.action {
            BoundAction::Release(action) => Some(action),
            BoundAction::Both { release, .. } => Some(release),
            BoundAction::Press(_) => None,
        }
    }

    pub fn into_action(self, pressed: bool) -> Option<Action> {
        match (self.action, pressed) {
            (BoundAction::Press(action), true) | (BoundAction::Release(action), false) => {
                Some(action)
            }
            (BoundAction::Both { press, .. }, true) => Some(press),
            (BoundAction::Both { release, .. }, false) => Some(release),
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, Hash)]
pub struct Key {
    pub trigger: Trigger,
    pub modifiers: Modifiers,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy, Hash)]
pub enum Trigger {
    Keysym(Keysym),
    CompositorMod,
    Modifier(ModKey),
    MouseLeft,
    MouseRight,
    MouseMiddle,
    MouseBack,
    MouseForward,
    WheelScrollDown,
    WheelScrollUp,
    WheelScrollLeft,
    WheelScrollRight,
    TouchpadScrollDown,
    TouchpadScrollUp,
    TouchpadScrollLeft,
    TouchpadScrollRight,
    TabletStylusButton1,
    TabletStylusButton2,
    TabletStylusButton3,
}

/// Returns whether `keysym` is a modifier key like `Shift_L`.
///
/// This function matches what the niri config considers modifiers.
/// So, it does not correspond exactly to `keysym.is_modifier_key()`.
/// For example, unlike XKB, `Caps_Lock` and `ISO_Next_Group` aren't considered modifiers.
pub fn is_keysym_modifier(keysym: Keysym) -> bool {
    ModKey::from_keysym(keysym).is_some()
}

impl Trigger {
    pub fn is_modifier(self) -> bool {
        match self {
            Self::CompositorMod | Self::Modifier(_) => true,
            Self::Keysym(keysym) => is_keysym_modifier(keysym),
            _ => false,
        }
    }

    pub fn is_generic_modifier(self) -> bool {
        matches!(self, Self::CompositorMod | Self::Modifier(_))
    }

    /// The modifier flags that this trigger sets, if it is a modifier key.
    pub fn implied_modifier(self) -> Modifiers {
        match self {
            Self::CompositorMod => Modifiers::COMPOSITOR,
            Self::Modifier(modifier) => modifier.to_modifiers(),
            Self::Keysym(keysym) => ModKey::from_keysym(keysym)
                .map_or(Modifiers::empty(), |modifier| modifier.to_modifiers()),
            _ => Modifiers::empty(),
        }
    }

    pub fn is_keyboard(self) -> bool {
        matches!(
            self,
            Trigger::Keysym(_) | Trigger::CompositorMod | Trigger::Modifier(_)
        )
    }

    pub fn is_scroll(self) -> bool {
        matches!(
            self,
            Trigger::WheelScrollDown
                | Trigger::WheelScrollUp
                | Trigger::WheelScrollLeft
                | Trigger::WheelScrollRight
                | Trigger::TouchpadScrollDown
                | Trigger::TouchpadScrollUp
                | Trigger::TouchpadScrollLeft
                | Trigger::TouchpadScrollRight
        )
    }
}

impl Key {
    /// Whether the two keys are triggered by the same key press.
    ///
    /// Two different keybinds can be triggered by the same key press. For example, a modifier key
    /// can be spelled as the modifier itself (`Alt`) or as its keysym (`Alt_L`).
    pub fn conflicts_with(&self, other: &Self) -> bool {
        // The trigger and the modifiers match exactly.
        //
        // All non-modifier triggers fall into this category.
        if *self == *other {
            return true;
        }

        // Modifiers include the trigger's implied modifier, so differing modifiers can never be
        // triggered by the same key press.
        if self.modifiers != other.modifiers {
            return false;
        }

        // Generic-modifier-only binds are press-order-independent, so only their modifier set
        // (which already includes the trigger implied modifier) has to match.
        (self.trigger.is_generic_modifier() && other.trigger.is_modifier())
            || (self.trigger.is_modifier() && other.trigger.is_generic_modifier())
    }
}

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct Modifiers : u8 {
        const CTRL = 1;
        const SHIFT = 1 << 1;
        const ALT = 1 << 2;
        const SUPER = 1 << 3;
        const ISO_LEVEL3_SHIFT = 1 << 4;
        const ISO_LEVEL5_SHIFT = 1 << 5;
        const COMPOSITOR = 1 << 6;
    }
}

#[derive(Deserialize, Debug, Default, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SwitchBinds {
    pub lid_open: Option<SwitchAction>,
    pub lid_close: Option<SwitchAction>,
    pub tablet_mode_on: Option<SwitchAction>,
    pub tablet_mode_off: Option<SwitchAction>,
}

impl MergeWith<SwitchBinds> for SwitchBinds {
    fn merge_with(&mut self, part: &SwitchBinds) {
        merge_clone_opt!(
            (self, part),
            lid_open,
            lid_close,
            tablet_mode_on,
            tablet_mode_off,
        );
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SwitchAction {
    pub spawn: Vec<String>,
}

// Remember to add new actions to the CLI enum too.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Quit(bool),
    ChangeVt(u8),
    Suspend,
    PowerKeySuspend,
    PowerOffMonitors,
    PowerOnMonitors,
    ToggleDebugTint,
    DebugToggleOpaqueRegions,
    DebugToggleDamage,
    ToggleTouchpad,
    Spawn(Vec<String>),
    SpawnSh(String),
    DoScreenTransition(Option<u16>),
    ConfirmScreenshot {
        write_to_disk: bool,
    },
    CancelScreenshot,
    ScreenshotTogglePointer,
    Screenshot(
        bool,
        bool,
        // Path; set via IPC only
        Option<String>,
    ),
    ScreenshotScreen(
        bool,
        bool,
        bool,
        // Path; set via IPC only
        Option<String>,
    ),
    ScreenshotWindow(
        bool,
        bool,
        bool,
        // Path; set via IPC only
        Option<String>,
    ),
    ScreenshotWindowById {
        id: u64,
        write_to_disk: bool,
        show_pointer: bool,
        send_notification: bool,
        path: Option<String>,
    },
    ToggleKeyboardShortcutsInhibit,
    CloseWindow,
    CloseWindowById(u64),
    FullscreenWindow,
    FullscreenWindowById(u64),
    ToggleWindowedFullscreen,
    ToggleWindowedFullscreenById(u64),
    SetWindowFullscreen,
    SetWindowFullscreenById(u64),
    UnsetWindowFullscreen,
    UnsetWindowFullscreenById(u64),
    SetWindowMaximizedToEdges,
    SetWindowMaximizedToEdgesById(u64),
    UnsetWindowMaximizedToEdges,
    UnsetWindowMaximizedToEdgesById(u64),
    SetWindowedFullscreen,
    SetWindowedFullscreenById(u64),
    UnsetWindowedFullscreen,
    UnsetWindowedFullscreenById(u64),
    FocusWindow(u64),
    FocusWindowInColumn(u8),
    FocusWindowPrevious(
        MruScope,
        MruFilter,
    ),
    FocusPanelNext,
    FocusPanelPrevious,
    FocusColumnLeft,
    FocusColumnLeftUnderMouse,
    FocusColumnRight,
    FocusColumnRightUnderMouse,
    FocusColumnFirst,
    FocusColumnLast,
    FocusColumnRightOrFirst,
    FocusColumnLeftOrLast,
    FocusColumn(usize),
    FocusWindowOrMonitorUp,
    FocusWindowOrMonitorDown,
    FocusColumnOrMonitorLeft,
    FocusColumnOrMonitorRight,
    FocusWindowDown,
    FocusWindowUp,
    FocusWindowDownOrColumnLeft,
    FocusWindowDownOrColumnRight,
    FocusWindowUpOrColumnLeft,
    FocusWindowUpOrColumnRight,
    FocusWindowOrWorkspaceDown,
    FocusWindowOrWorkspaceUp,
    FocusWindowTop,
    FocusWindowBottom,
    FocusWindowDownOrTop,
    FocusWindowUpOrBottom,
    MoveColumnLeft(bool),
    MoveColumnRight(bool),
    MoveColumnToFirst(bool),
    MoveColumnToLast(bool),
    MoveColumnLeftOrToMonitorLeft,
    MoveColumnRightOrToMonitorRight,
    MoveColumnToIndex(
        usize,
        bool,
    ),
    MoveWindowDown(bool),
    MoveWindowUp(bool),
    MoveWindowDownOrToWorkspaceDown,
    MoveWindowUpOrToWorkspaceUp,
    ConsumeOrExpelWindowLeft,
    ConsumeOrExpelWindowLeftById(u64),
    ConsumeOrExpelWindowRight,
    ConsumeOrExpelWindowRightById(u64),
    ConsumeWindowIntoColumn,
    ExpelWindowFromColumn,
    SwapWindowLeft(bool),
    SwapWindowRight(bool),
    ToggleColumnTabbedDisplay,
    SetColumnDisplay(ColumnDisplay),
    CenterColumn,
    CenterWindow,
    CenterWindowById(u64),
    CenterVisibleColumns,
    FocusWorkspaceDown(bool),
    FocusWorkspaceDownUnderMouse,
    FocusWorkspaceUp(bool),
    FocusWorkspaceUpUnderMouse,
    FocusWorkspace(
        WorkspaceReference,
        bool,
    ),
    FocusWorkspacePrevious(bool),
    MoveWindowToWorkspaceDown(bool),
    MoveWindowToWorkspaceUp(bool),
    MoveWindowToWorkspace(
        WorkspaceReference,
        bool,
    ),
    MoveWindowToWorkspaceById {
        window_id: u64,
        reference: WorkspaceReference,
        focus: bool,
    },
    MoveWindowToNewWorkspaceBelow(
        Option<WorkspaceReference>,
        bool,
    ),
    MoveWindowToNewWorkspaceAbove(
        Option<WorkspaceReference>,
        bool,
    ),
    MoveColumnToNewWorkspaceBelow(
        Option<WorkspaceReference>,
        bool,
    ),
    MoveColumnToNewWorkspaceAbove(
        Option<WorkspaceReference>,
        bool,
    ),
    MoveColumnToWorkspaceDown(bool),
    MoveColumnToWorkspaceUp(bool),
    MoveColumnToWorkspace(
        WorkspaceReference,
        bool,
    ),
    MoveWorkspaceDown,
    MoveWorkspaceUp,
    MoveWorkspaceToIndex(usize),
    MoveWorkspaceToIndexByRef {
        new_idx: usize,
        reference: WorkspaceReference,
    },
    MoveWorkspaceToMonitorByRef {
        output_name: String,
        reference: WorkspaceReference,
    },
    MoveWorkspaceToMonitor(String),
    SetWorkspaceName(String),
    SetWorkspaceNameByRef {
        name: String,
        reference: WorkspaceReference,
    },
    UnsetWorkspaceName,
    UnsetWorkSpaceNameByRef(WorkspaceReference),
    FocusMonitorLeft,
    FocusMonitorRight,
    FocusMonitorDown,
    FocusMonitorUp,
    FocusMonitorPrevious,
    FocusMonitorNext,
    FocusMonitor(String),
    MoveWindowToMonitorLeft,
    MoveWindowToMonitorRight,
    MoveWindowToMonitorDown,
    MoveWindowToMonitorUp,
    MoveWindowToMonitorPrevious,
    MoveWindowToMonitorNext,
    MoveWindowToMonitor(String),
    MoveWindowToMonitorById {
        id: u64,
        output: String,
    },
    MoveColumnToMonitorLeft,
    MoveColumnToMonitorRight,
    MoveColumnToMonitorDown,
    MoveColumnToMonitorUp,
    MoveColumnToMonitorPrevious,
    MoveColumnToMonitorNext,
    MoveColumnToMonitor(String),
    SetWindowWidth(SizeChange),
    SetWindowWidthById {
        id: u64,
        change: SizeChange,
    },
    SetWindowHeight(SizeChange),
    SetWindowHeightById {
        id: u64,
        change: SizeChange,
    },
    ResetWindowHeight,
    ResetWindowHeightById(u64),
    SwitchPresetColumnWidth,
    SwitchPresetColumnWidthBack,
    SwitchPresetWindowWidth,
    SwitchPresetWindowWidthBack,
    SwitchPresetWindowWidthById(u64),
    SwitchPresetWindowWidthBackById(u64),
    SwitchPresetWindowHeight,
    SwitchPresetWindowHeightBack,
    SwitchPresetWindowHeightById(u64),
    SwitchPresetWindowHeightBackById(u64),
    MaximizeColumn,
    MaximizeWindowToEdges,
    MaximizeWindowToEdgesById(u64),
    SetColumnWidth(SizeChange),
    ExpandColumnToAvailableWidth,
    SwitchLayout(LayoutSwitchTarget),
    ShowHotkeyOverlay,
    MoveWorkspaceToMonitorLeft,
    MoveWorkspaceToMonitorRight,
    MoveWorkspaceToMonitorDown,
    MoveWorkspaceToMonitorUp,
    MoveWorkspaceToMonitorPrevious,
    MoveWorkspaceToMonitorNext,
    ToggleWindowFloating,
    ToggleWindowFloatingById(u64),
    ToggleWindowPinned,
    ToggleWindowPinnedById(u64),
    MoveWindowToScratchpad,
    MoveWindowToScratchpadById(u64),
    ToggleScratchpad,
    MoveWindowToFloating,
    MoveWindowToFloatingById(u64),
    MoveWindowToTiling,
    MoveWindowToTilingById(u64),
    FocusFloating,
    FocusTiling,
    SwitchFocusBetweenFloatingAndTiling,
    MoveFloatingWindowById {
        id: Option<u64>,
        x: PositionChange,
        y: PositionChange,
    },
    ToggleWindowRuleOpacity,
    ToggleWindowRuleOpacityById(u64),
    SetDynamicCastWindow,
    SetDynamicCastWindowById(u64),
    SetDynamicCastMonitor(Option<String>),
    ClearDynamicCastTarget,
    StopCast(u64),
    ToggleOverview,
    OpenOverview,
    CloseOverview,
    ToggleWindowUrgent(u64),
    SetWindowUrgent(u64),
    UnsetWindowUrgent(u64),
    LoadConfigFile(Option<String>),
    MruAdvance {
        direction: MruDirection,
        scope: Option<MruScope>,
        filter: Option<MruFilter>,
    },
    MruConfirm,
    MruCancel,
    MruCloseCurrentWindow,
    MruFirst,
    MruLast,
    MruSetScope(MruScope),
    MruCycleScope,
    GlobalShortcutActivateAction(u32),
    GlobalShortcutDeactivateAction(u32),
    XxHotkeyPress(u32),
    XxHotkeyRelease(u32),
    ForceSendFrameCallbacks,

    // Used in tests
    TestAction,
}

impl From<niri_ipc::Action> for Action {
    fn from(value: niri_ipc::Action) -> Self {
        match value {
            niri_ipc::Action::Quit { skip_confirmation } => Self::Quit(skip_confirmation),
            niri_ipc::Action::ChangeVt { vt } => Self::ChangeVt(vt),
            niri_ipc::Action::PowerOffMonitors {} => Self::PowerOffMonitors,
            niri_ipc::Action::PowerOnMonitors {} => Self::PowerOnMonitors,
            niri_ipc::Action::Spawn { command } => Self::Spawn(command),
            niri_ipc::Action::SpawnSh { command } => Self::SpawnSh(command),
            niri_ipc::Action::DoScreenTransition { delay_ms } => Self::DoScreenTransition(delay_ms),
            niri_ipc::Action::Screenshot {
                show_pointer,
                send_notification,
                path,
            } => Self::Screenshot(show_pointer, send_notification, path),
            niri_ipc::Action::ScreenshotScreen {
                write_to_disk,
                show_pointer,
                send_notification,
                path,
            } => Self::ScreenshotScreen(write_to_disk, show_pointer, send_notification, path),
            niri_ipc::Action::ScreenshotWindow {
                id: None,
                write_to_disk,
                show_pointer,
                send_notification,
                path,
            } => Self::ScreenshotWindow(write_to_disk, show_pointer, send_notification, path),
            niri_ipc::Action::ScreenshotWindow {
                id: Some(id),
                write_to_disk,
                show_pointer,
                send_notification,
                path,
            } => Self::ScreenshotWindowById {
                id,
                write_to_disk,
                show_pointer,
                send_notification,
                path,
            },
            niri_ipc::Action::ToggleKeyboardShortcutsInhibit {} => {
                Self::ToggleKeyboardShortcutsInhibit
            }
            niri_ipc::Action::CloseWindow { id: None } => Self::CloseWindow,
            niri_ipc::Action::CloseWindow { id: Some(id) } => Self::CloseWindowById(id),
            niri_ipc::Action::FullscreenWindow { id: None } => Self::FullscreenWindow,
            niri_ipc::Action::FullscreenWindow { id: Some(id) } => Self::FullscreenWindowById(id),
            niri_ipc::Action::ToggleWindowedFullscreen { id: None } => {
                Self::ToggleWindowedFullscreen
            }
            niri_ipc::Action::ToggleWindowedFullscreen { id: Some(id) } => {
                Self::ToggleWindowedFullscreenById(id)
            }
            niri_ipc::Action::SetWindowFullscreen { id: None } => Self::SetWindowFullscreen,
            niri_ipc::Action::SetWindowFullscreen { id: Some(id) } => {
                Self::SetWindowFullscreenById(id)
            }
            niri_ipc::Action::UnsetWindowFullscreen { id: None } => Self::UnsetWindowFullscreen,
            niri_ipc::Action::UnsetWindowFullscreen { id: Some(id) } => {
                Self::UnsetWindowFullscreenById(id)
            }
            niri_ipc::Action::SetWindowMaximizedToEdges { id: None } => {
                Self::SetWindowMaximizedToEdges
            }
            niri_ipc::Action::SetWindowMaximizedToEdges { id: Some(id) } => {
                Self::SetWindowMaximizedToEdgesById(id)
            }
            niri_ipc::Action::UnsetWindowMaximizedToEdges { id: None } => {
                Self::UnsetWindowMaximizedToEdges
            }
            niri_ipc::Action::UnsetWindowMaximizedToEdges { id: Some(id) } => {
                Self::UnsetWindowMaximizedToEdgesById(id)
            }
            niri_ipc::Action::SetWindowedFullscreen { id: None } => Self::SetWindowedFullscreen,
            niri_ipc::Action::SetWindowedFullscreen { id: Some(id) } => {
                Self::SetWindowedFullscreenById(id)
            }
            niri_ipc::Action::UnsetWindowedFullscreen { id: None } => Self::UnsetWindowedFullscreen,
            niri_ipc::Action::UnsetWindowedFullscreen { id: Some(id) } => {
                Self::UnsetWindowedFullscreenById(id)
            }
            niri_ipc::Action::FocusWindow { id } => Self::FocusWindow(id),
            niri_ipc::Action::FocusWindowInColumn { index } => Self::FocusWindowInColumn(index),
            niri_ipc::Action::FocusWindowPrevious { scope, filter } => Self::FocusWindowPrevious(
                match scope {
                    None | Some(niri_ipc::RecentWindowsScope::All) => MruScope::All,
                    Some(niri_ipc::RecentWindowsScope::Output) => MruScope::Output,
                    Some(niri_ipc::RecentWindowsScope::Workspace) => MruScope::Workspace,
                },
                match filter {
                    None | Some(niri_ipc::RecentWindowsFilter::All) => MruFilter::All,
                    Some(niri_ipc::RecentWindowsFilter::AppId) => MruFilter::AppId,
                },
            ),
            niri_ipc::Action::FocusPanelNext {} => Self::FocusPanelNext,
            niri_ipc::Action::FocusPanelPrevious {} => Self::FocusPanelPrevious,
            niri_ipc::Action::FocusColumnLeft {} => Self::FocusColumnLeft,
            niri_ipc::Action::FocusColumnRight {} => Self::FocusColumnRight,
            niri_ipc::Action::FocusColumnFirst {} => Self::FocusColumnFirst,
            niri_ipc::Action::FocusColumnLast {} => Self::FocusColumnLast,
            niri_ipc::Action::FocusColumnRightOrFirst {} => Self::FocusColumnRightOrFirst,
            niri_ipc::Action::FocusColumnLeftOrLast {} => Self::FocusColumnLeftOrLast,
            niri_ipc::Action::FocusColumn { index } => Self::FocusColumn(index),
            niri_ipc::Action::FocusWindowOrMonitorUp {} => Self::FocusWindowOrMonitorUp,
            niri_ipc::Action::FocusWindowOrMonitorDown {} => Self::FocusWindowOrMonitorDown,
            niri_ipc::Action::FocusColumnOrMonitorLeft {} => Self::FocusColumnOrMonitorLeft,
            niri_ipc::Action::FocusColumnOrMonitorRight {} => Self::FocusColumnOrMonitorRight,
            niri_ipc::Action::FocusWindowDown {} => Self::FocusWindowDown,
            niri_ipc::Action::FocusWindowUp {} => Self::FocusWindowUp,
            niri_ipc::Action::FocusWindowDownOrColumnLeft {} => Self::FocusWindowDownOrColumnLeft,
            niri_ipc::Action::FocusWindowDownOrColumnRight {} => Self::FocusWindowDownOrColumnRight,
            niri_ipc::Action::FocusWindowUpOrColumnLeft {} => Self::FocusWindowUpOrColumnLeft,
            niri_ipc::Action::FocusWindowUpOrColumnRight {} => Self::FocusWindowUpOrColumnRight,
            niri_ipc::Action::FocusWindowOrWorkspaceDown {} => Self::FocusWindowOrWorkspaceDown,
            niri_ipc::Action::FocusWindowOrWorkspaceUp {} => Self::FocusWindowOrWorkspaceUp,
            niri_ipc::Action::FocusWindowTop {} => Self::FocusWindowTop,
            niri_ipc::Action::FocusWindowBottom {} => Self::FocusWindowBottom,
            niri_ipc::Action::FocusWindowDownOrTop {} => Self::FocusWindowDownOrTop,
            niri_ipc::Action::FocusWindowUpOrBottom {} => Self::FocusWindowUpOrBottom,
            niri_ipc::Action::MoveColumnLeft { focus } => Self::MoveColumnLeft(focus),
            niri_ipc::Action::MoveColumnRight { focus } => Self::MoveColumnRight(focus),
            niri_ipc::Action::MoveColumnToFirst { focus } => Self::MoveColumnToFirst(focus),
            niri_ipc::Action::MoveColumnToLast { focus } => Self::MoveColumnToLast(focus),
            niri_ipc::Action::MoveColumnToIndex { index, focus } => {
                Self::MoveColumnToIndex(index, focus)
            }
            niri_ipc::Action::MoveColumnLeftOrToMonitorLeft {} => {
                Self::MoveColumnLeftOrToMonitorLeft
            }
            niri_ipc::Action::MoveColumnRightOrToMonitorRight {} => {
                Self::MoveColumnRightOrToMonitorRight
            }
            niri_ipc::Action::MoveWindowDown { focus } => Self::MoveWindowDown(focus),
            niri_ipc::Action::MoveWindowUp { focus } => Self::MoveWindowUp(focus),
            niri_ipc::Action::MoveWindowDownOrToWorkspaceDown {} => {
                Self::MoveWindowDownOrToWorkspaceDown
            }
            niri_ipc::Action::MoveWindowUpOrToWorkspaceUp {} => Self::MoveWindowUpOrToWorkspaceUp,
            niri_ipc::Action::ConsumeOrExpelWindowLeft { id: None } => {
                Self::ConsumeOrExpelWindowLeft
            }
            niri_ipc::Action::ConsumeOrExpelWindowLeft { id: Some(id) } => {
                Self::ConsumeOrExpelWindowLeftById(id)
            }
            niri_ipc::Action::ConsumeOrExpelWindowRight { id: None } => {
                Self::ConsumeOrExpelWindowRight
            }
            niri_ipc::Action::ConsumeOrExpelWindowRight { id: Some(id) } => {
                Self::ConsumeOrExpelWindowRightById(id)
            }
            niri_ipc::Action::ConsumeWindowIntoColumn {} => Self::ConsumeWindowIntoColumn,
            niri_ipc::Action::ExpelWindowFromColumn {} => Self::ExpelWindowFromColumn,
            niri_ipc::Action::SwapWindowRight { focus } => Self::SwapWindowRight(focus),
            niri_ipc::Action::SwapWindowLeft { focus } => Self::SwapWindowLeft(focus),
            niri_ipc::Action::ToggleColumnTabbedDisplay {} => Self::ToggleColumnTabbedDisplay,
            niri_ipc::Action::SetColumnDisplay { display } => Self::SetColumnDisplay(display),
            niri_ipc::Action::CenterColumn {} => Self::CenterColumn,
            niri_ipc::Action::CenterWindow { id: None } => Self::CenterWindow,
            niri_ipc::Action::CenterWindow { id: Some(id) } => Self::CenterWindowById(id),
            niri_ipc::Action::CenterVisibleColumns {} => Self::CenterVisibleColumns,
            niri_ipc::Action::FocusWorkspaceDown { skip_animation } => {
                Self::FocusWorkspaceDown(skip_animation)
            }
            niri_ipc::Action::FocusWorkspaceUp { skip_animation } => {
                Self::FocusWorkspaceUp(skip_animation)
            }
            niri_ipc::Action::FocusWorkspace {
                reference,
                skip_animation,
            } => Self::FocusWorkspace(WorkspaceReference::from(reference), skip_animation),
            niri_ipc::Action::FocusWorkspacePrevious { skip_animation } => {
                Self::FocusWorkspacePrevious(skip_animation)
            }
            niri_ipc::Action::MoveWindowToWorkspaceDown { focus } => {
                Self::MoveWindowToWorkspaceDown(focus)
            }
            niri_ipc::Action::MoveWindowToWorkspaceUp { focus } => {
                Self::MoveWindowToWorkspaceUp(focus)
            }
            niri_ipc::Action::MoveWindowToWorkspace {
                window_id: None,
                reference,
                focus,
            } => Self::MoveWindowToWorkspace(WorkspaceReference::from(reference), focus),
            niri_ipc::Action::MoveWindowToWorkspace {
                window_id: Some(window_id),
                reference,
                focus,
            } => Self::MoveWindowToWorkspaceById {
                window_id,
                reference: WorkspaceReference::from(reference),
                focus,
            },
            niri_ipc::Action::MoveWindowToNewWorkspaceBelow { reference, focus } => {
                Self::MoveWindowToNewWorkspaceBelow(reference.map(WorkspaceReference::from), focus)
            }
            niri_ipc::Action::MoveWindowToNewWorkspaceAbove { reference, focus } => {
                Self::MoveWindowToNewWorkspaceAbove(reference.map(WorkspaceReference::from), focus)
            }
            niri_ipc::Action::MoveColumnToNewWorkspaceBelow { reference, focus } => {
                Self::MoveColumnToNewWorkspaceBelow(reference.map(WorkspaceReference::from), focus)
            }
            niri_ipc::Action::MoveColumnToNewWorkspaceAbove { reference, focus } => {
                Self::MoveColumnToNewWorkspaceAbove(reference.map(WorkspaceReference::from), focus)
            }
            niri_ipc::Action::MoveColumnToWorkspaceDown { focus } => {
                Self::MoveColumnToWorkspaceDown(focus)
            }
            niri_ipc::Action::MoveColumnToWorkspaceUp { focus } => {
                Self::MoveColumnToWorkspaceUp(focus)
            }
            niri_ipc::Action::MoveColumnToWorkspace { reference, focus } => {
                Self::MoveColumnToWorkspace(WorkspaceReference::from(reference), focus)
            }
            niri_ipc::Action::MoveWorkspaceDown {} => Self::MoveWorkspaceDown,
            niri_ipc::Action::MoveWorkspaceUp {} => Self::MoveWorkspaceUp,
            niri_ipc::Action::SetWorkspaceName {
                name,
                workspace: None,
            } => Self::SetWorkspaceName(name),
            niri_ipc::Action::SetWorkspaceName {
                name,
                workspace: Some(reference),
            } => Self::SetWorkspaceNameByRef {
                name,
                reference: WorkspaceReference::from(reference),
            },
            niri_ipc::Action::UnsetWorkspaceName { reference: None } => Self::UnsetWorkspaceName,
            niri_ipc::Action::UnsetWorkspaceName {
                reference: Some(reference),
            } => Self::UnsetWorkSpaceNameByRef(WorkspaceReference::from(reference)),
            niri_ipc::Action::FocusMonitorLeft {} => Self::FocusMonitorLeft,
            niri_ipc::Action::FocusMonitorRight {} => Self::FocusMonitorRight,
            niri_ipc::Action::FocusMonitorDown {} => Self::FocusMonitorDown,
            niri_ipc::Action::FocusMonitorUp {} => Self::FocusMonitorUp,
            niri_ipc::Action::FocusMonitorPrevious {} => Self::FocusMonitorPrevious,
            niri_ipc::Action::FocusMonitorNext {} => Self::FocusMonitorNext,
            niri_ipc::Action::FocusMonitor { output } => Self::FocusMonitor(output),
            niri_ipc::Action::MoveWindowToMonitorLeft {} => Self::MoveWindowToMonitorLeft,
            niri_ipc::Action::MoveWindowToMonitorRight {} => Self::MoveWindowToMonitorRight,
            niri_ipc::Action::MoveWindowToMonitorDown {} => Self::MoveWindowToMonitorDown,
            niri_ipc::Action::MoveWindowToMonitorUp {} => Self::MoveWindowToMonitorUp,
            niri_ipc::Action::MoveWindowToMonitorPrevious {} => Self::MoveWindowToMonitorPrevious,
            niri_ipc::Action::MoveWindowToMonitorNext {} => Self::MoveWindowToMonitorNext,
            niri_ipc::Action::MoveWindowToMonitor { id: None, output } => {
                Self::MoveWindowToMonitor(output)
            }
            niri_ipc::Action::MoveWindowToMonitor {
                id: Some(id),
                output,
            } => Self::MoveWindowToMonitorById { id, output },
            niri_ipc::Action::MoveColumnToMonitorLeft {} => Self::MoveColumnToMonitorLeft,
            niri_ipc::Action::MoveColumnToMonitorRight {} => Self::MoveColumnToMonitorRight,
            niri_ipc::Action::MoveColumnToMonitorDown {} => Self::MoveColumnToMonitorDown,
            niri_ipc::Action::MoveColumnToMonitorUp {} => Self::MoveColumnToMonitorUp,
            niri_ipc::Action::MoveColumnToMonitorPrevious {} => Self::MoveColumnToMonitorPrevious,
            niri_ipc::Action::MoveColumnToMonitorNext {} => Self::MoveColumnToMonitorNext,
            niri_ipc::Action::MoveColumnToMonitor { output } => Self::MoveColumnToMonitor(output),
            niri_ipc::Action::SetWindowWidth { id: None, change } => Self::SetWindowWidth(change),
            niri_ipc::Action::SetWindowWidth {
                id: Some(id),
                change,
            } => Self::SetWindowWidthById { id, change },
            niri_ipc::Action::SetWindowHeight { id: None, change } => Self::SetWindowHeight(change),
            niri_ipc::Action::SetWindowHeight {
                id: Some(id),
                change,
            } => Self::SetWindowHeightById { id, change },
            niri_ipc::Action::ResetWindowHeight { id: None } => Self::ResetWindowHeight,
            niri_ipc::Action::ResetWindowHeight { id: Some(id) } => Self::ResetWindowHeightById(id),
            niri_ipc::Action::SwitchPresetColumnWidth {} => Self::SwitchPresetColumnWidth,
            niri_ipc::Action::SwitchPresetColumnWidthBack {} => Self::SwitchPresetColumnWidthBack,
            niri_ipc::Action::SwitchPresetWindowWidth { id: None } => Self::SwitchPresetWindowWidth,
            niri_ipc::Action::SwitchPresetWindowWidthBack { id: None } => {
                Self::SwitchPresetWindowWidthBack
            }
            niri_ipc::Action::SwitchPresetWindowWidth { id: Some(id) } => {
                Self::SwitchPresetWindowWidthById(id)
            }
            niri_ipc::Action::SwitchPresetWindowWidthBack { id: Some(id) } => {
                Self::SwitchPresetWindowWidthBackById(id)
            }
            niri_ipc::Action::SwitchPresetWindowHeight { id: None } => {
                Self::SwitchPresetWindowHeight
            }
            niri_ipc::Action::SwitchPresetWindowHeightBack { id: None } => {
                Self::SwitchPresetWindowHeightBack
            }
            niri_ipc::Action::SwitchPresetWindowHeight { id: Some(id) } => {
                Self::SwitchPresetWindowHeightById(id)
            }
            niri_ipc::Action::SwitchPresetWindowHeightBack { id: Some(id) } => {
                Self::SwitchPresetWindowHeightBackById(id)
            }
            niri_ipc::Action::MaximizeColumn {} => Self::MaximizeColumn,
            niri_ipc::Action::MaximizeWindowToEdges { id: None } => Self::MaximizeWindowToEdges,
            niri_ipc::Action::MaximizeWindowToEdges { id: Some(id) } => {
                Self::MaximizeWindowToEdgesById(id)
            }
            niri_ipc::Action::SetColumnWidth { change } => Self::SetColumnWidth(change),
            niri_ipc::Action::ExpandColumnToAvailableWidth {} => Self::ExpandColumnToAvailableWidth,
            niri_ipc::Action::SwitchLayout { layout } => Self::SwitchLayout(layout),
            niri_ipc::Action::ShowHotkeyOverlay {} => Self::ShowHotkeyOverlay,
            niri_ipc::Action::MoveWorkspaceToMonitorLeft {} => Self::MoveWorkspaceToMonitorLeft,
            niri_ipc::Action::MoveWorkspaceToMonitorRight {} => Self::MoveWorkspaceToMonitorRight,
            niri_ipc::Action::MoveWorkspaceToMonitorDown {} => Self::MoveWorkspaceToMonitorDown,
            niri_ipc::Action::MoveWorkspaceToMonitorUp {} => Self::MoveWorkspaceToMonitorUp,
            niri_ipc::Action::MoveWorkspaceToMonitorPrevious {} => {
                Self::MoveWorkspaceToMonitorPrevious
            }
            niri_ipc::Action::MoveWorkspaceToIndex {
                index,
                reference: Some(reference),
            } => Self::MoveWorkspaceToIndexByRef {
                new_idx: index,
                reference: WorkspaceReference::from(reference),
            },
            niri_ipc::Action::MoveWorkspaceToIndex {
                index,
                reference: None,
            } => Self::MoveWorkspaceToIndex(index),
            niri_ipc::Action::MoveWorkspaceToMonitor {
                output,
                reference: Some(reference),
            } => Self::MoveWorkspaceToMonitorByRef {
                output_name: output,
                reference: WorkspaceReference::from(reference),
            },
            niri_ipc::Action::MoveWorkspaceToMonitor {
                output,
                reference: None,
            } => Self::MoveWorkspaceToMonitor(output),
            niri_ipc::Action::MoveWorkspaceToMonitorNext {} => Self::MoveWorkspaceToMonitorNext,
            niri_ipc::Action::ToggleDebugTint {} => Self::ToggleDebugTint,
            niri_ipc::Action::DebugToggleOpaqueRegions {} => Self::DebugToggleOpaqueRegions,
            niri_ipc::Action::DebugToggleDamage {} => Self::DebugToggleDamage,
            niri_ipc::Action::ToggleTouchpad {} => Self::ToggleTouchpad,
            niri_ipc::Action::ToggleWindowFloating { id: None } => Self::ToggleWindowFloating,
            niri_ipc::Action::ToggleWindowFloating { id: Some(id) } => {
                Self::ToggleWindowFloatingById(id)
            }
            niri_ipc::Action::ToggleWindowPinned { id: None } => Self::ToggleWindowPinned,
            niri_ipc::Action::ToggleWindowPinned { id: Some(id) } => {
                Self::ToggleWindowPinnedById(id)
            }
            niri_ipc::Action::MoveWindowToScratchpad { id: None } => Self::MoveWindowToScratchpad,
            niri_ipc::Action::MoveWindowToScratchpad { id: Some(id) } => {
                Self::MoveWindowToScratchpadById(id)
            }
            niri_ipc::Action::ToggleScratchpad {} => Self::ToggleScratchpad,
            niri_ipc::Action::MoveWindowToFloating { id: None } => Self::MoveWindowToFloating,
            niri_ipc::Action::MoveWindowToFloating { id: Some(id) } => {
                Self::MoveWindowToFloatingById(id)
            }
            niri_ipc::Action::MoveWindowToTiling { id: None } => Self::MoveWindowToTiling,
            niri_ipc::Action::MoveWindowToTiling { id: Some(id) } => {
                Self::MoveWindowToTilingById(id)
            }
            niri_ipc::Action::FocusFloating {} => Self::FocusFloating,
            niri_ipc::Action::FocusTiling {} => Self::FocusTiling,
            niri_ipc::Action::SwitchFocusBetweenFloatingAndTiling {} => {
                Self::SwitchFocusBetweenFloatingAndTiling
            }
            niri_ipc::Action::MoveFloatingWindow { id, x, y } => {
                Self::MoveFloatingWindowById { id, x, y }
            }
            niri_ipc::Action::ToggleWindowRuleOpacity { id: None } => Self::ToggleWindowRuleOpacity,
            niri_ipc::Action::ToggleWindowRuleOpacity { id: Some(id) } => {
                Self::ToggleWindowRuleOpacityById(id)
            }
            niri_ipc::Action::SetDynamicCastWindow { id: None } => Self::SetDynamicCastWindow,
            niri_ipc::Action::SetDynamicCastWindow { id: Some(id) } => {
                Self::SetDynamicCastWindowById(id)
            }
            niri_ipc::Action::SetDynamicCastMonitor { output } => {
                Self::SetDynamicCastMonitor(output)
            }
            niri_ipc::Action::ClearDynamicCastTarget {} => Self::ClearDynamicCastTarget,
            niri_ipc::Action::StopCast { session_id } => Self::StopCast(session_id),
            niri_ipc::Action::ToggleOverview {} => Self::ToggleOverview,
            niri_ipc::Action::OpenOverview {} => Self::OpenOverview,
            niri_ipc::Action::CloseOverview {} => Self::CloseOverview,
            niri_ipc::Action::ToggleWindowUrgent { id } => Self::ToggleWindowUrgent(id),
            niri_ipc::Action::SetWindowUrgent { id } => Self::SetWindowUrgent(id),
            niri_ipc::Action::UnsetWindowUrgent { id } => Self::UnsetWindowUrgent(id),
            niri_ipc::Action::LoadConfigFile { path } => Self::LoadConfigFile(path),
            niri_ipc::Action::ForceSendFrameCallbacks {} => Self::ForceSendFrameCallbacks,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum WorkspaceReference {
    Id(u64),
    Index(u8),
    Name(String),
}

impl From<WorkspaceReferenceArg> for WorkspaceReference {
    fn from(reference: WorkspaceReferenceArg) -> WorkspaceReference {
        match reference {
            WorkspaceReferenceArg::Id(id) => Self::Id(id),
            WorkspaceReferenceArg::Index(i) => Self::Index(i),
            WorkspaceReferenceArg::Name(n) => Self::Name(n),
        }
    }
}

impl FromStr for Key {
    type Err = miette::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.contains('\0') {
            return Err(miette!("invalid key with a null byte: {s:?}"));
        }

        let mut written_modifiers: Vec<(Modifiers, &str)> = Vec::new();

        let mut split = s.split('+');
        let key = split.next_back().unwrap();

        for part in split {
            let part = part.trim();
            let modifier = if part.eq_ignore_ascii_case("mod") {
                Modifiers::COMPOSITOR
            } else if part.eq_ignore_ascii_case("ctrl") || part.eq_ignore_ascii_case("control") {
                Modifiers::CTRL
            } else if part.eq_ignore_ascii_case("shift") {
                Modifiers::SHIFT
            } else if part.eq_ignore_ascii_case("alt") {
                Modifiers::ALT
            } else if part.eq_ignore_ascii_case("super") || part.eq_ignore_ascii_case("win") {
                Modifiers::SUPER
            } else if part.eq_ignore_ascii_case("iso_level3_shift")
                || part.eq_ignore_ascii_case("mod5")
            {
                Modifiers::ISO_LEVEL3_SHIFT
            } else if part.eq_ignore_ascii_case("iso_level5_shift")
                || part.eq_ignore_ascii_case("mod3")
            {
                Modifiers::ISO_LEVEL5_SHIFT
            } else {
                return Err(miette!("invalid modifier: {part}"));
            };

            written_modifiers.push((modifier, part));
        }

        let trigger = if key.eq_ignore_ascii_case("MouseLeft") {
            Trigger::MouseLeft
        } else if key.eq_ignore_ascii_case("MouseRight") {
            Trigger::MouseRight
        } else if key.eq_ignore_ascii_case("MouseMiddle") {
            Trigger::MouseMiddle
        } else if key.eq_ignore_ascii_case("MouseBack") {
            Trigger::MouseBack
        } else if key.eq_ignore_ascii_case("MouseForward") {
            Trigger::MouseForward
        } else if key.eq_ignore_ascii_case("WheelScrollDown") {
            Trigger::WheelScrollDown
        } else if key.eq_ignore_ascii_case("WheelScrollUp") {
            Trigger::WheelScrollUp
        } else if key.eq_ignore_ascii_case("WheelScrollLeft") {
            Trigger::WheelScrollLeft
        } else if key.eq_ignore_ascii_case("WheelScrollRight") {
            Trigger::WheelScrollRight
        } else if key.eq_ignore_ascii_case("TouchpadScrollDown") {
            Trigger::TouchpadScrollDown
        } else if key.eq_ignore_ascii_case("TouchpadScrollUp") {
            Trigger::TouchpadScrollUp
        } else if key.eq_ignore_ascii_case("TouchpadScrollLeft") {
            Trigger::TouchpadScrollLeft
        } else if key.eq_ignore_ascii_case("TouchpadScrollRight") {
            Trigger::TouchpadScrollRight
        } else if key.eq_ignore_ascii_case("TabletStylusButton1") {
            Trigger::TabletStylusButton1
        } else if key.eq_ignore_ascii_case("TabletStylusButton2") {
            Trigger::TabletStylusButton2
        } else if key.eq_ignore_ascii_case("TabletStylusButton3") {
            Trigger::TabletStylusButton3
        } else if key.eq_ignore_ascii_case("Mod") {
            Trigger::CompositorMod
        } else if key.eq_ignore_ascii_case("Ctrl") || key.eq_ignore_ascii_case("Control") {
            Trigger::Modifier(ModKey::Ctrl)
        } else if key.eq_ignore_ascii_case("Shift") {
            Trigger::Modifier(ModKey::Shift)
        } else if key.eq_ignore_ascii_case("Alt") {
            Trigger::Modifier(ModKey::Alt)
        } else if key.eq_ignore_ascii_case("Super") || key.eq_ignore_ascii_case("Win") {
            Trigger::Modifier(ModKey::Super)
        } else if key.eq_ignore_ascii_case("ISO_Level3_Shift") || key.eq_ignore_ascii_case("Mod5") {
            Trigger::Modifier(ModKey::IsoLevel3Shift)
        } else if key.eq_ignore_ascii_case("ISO_Level5_Shift") || key.eq_ignore_ascii_case("Mod3") {
            Trigger::Modifier(ModKey::IsoLevel5Shift)
        } else {
            let mut keysym = keysym_from_name(key, KEYSYM_CASE_INSENSITIVE);

            let with_xf86;
            let mut final_key = key;
            if keysym.raw() == KEY_NoSymbol {
                // If the key didn't match, try it with an XF86 prefix.
                // This way, you can write e.g. AudioMute instead of XF86AudioMute.
                //
                // This is actually needed for the xdg-desktop-portal-gnome implementation of the
                // GlobalShortcuts portal, as it will request non-XF86-prefixed names. Mutter then
                // does this same exact prefixing:
                // https://gitlab.gnome.org/GNOME/mutter/-/blob/b48811767189fb5446bd1b831e98271a21866e09/src/core/meta-accel-parse.c#L302-311
                with_xf86 = format!("XF86{key}");
                keysym = keysym_from_name(&with_xf86, KEYSYM_CASE_INSENSITIVE);
                if keysym.raw() != KEY_NoSymbol {
                    final_key = &with_xf86;
                }
            }

            // The keyboard event handling code can receive either
            // XF86ScreenSaver or XF86Screensaver, because there is no
            // case mapping defined between these keysyms. If we just
            // use the case-insensitive version of keysym_from_name it
            // is not possible to bind the uppercase version, because the
            // case-insensitive match prefers the lowercase version when
            // there is a choice.
            //
            // Therefore, when we match this key with the initial
            // case-insensitive match we try a further case-sensitive match
            // (so that either key can be bound). If that fails, we change
            // to the uppercase version because:
            //
            // - A comment in xkb_keysym_from_name (in libxkbcommon) tells us that the uppercase
            //   version is the "best" of the two. [0]
            // - The xkbcommon crate only has a constant for ScreenSaver. [1]
            //
            // [0]: https://github.com/xkbcommon/libxkbcommon/blob/45a118d5325b051343b4b174f60c1434196fa7d4/src/keysym.c#L276
            // [1]: https://docs.rs/xkbcommon/latest/xkbcommon/xkb/keysyms/index.html#:~:text=KEY%5FXF86ScreenSaver
            //
            // See https://github.com/niri-wm/niri/issues/1969
            if keysym == Keysym::XF86_Screensaver {
                keysym = keysym_from_name(final_key, KEYSYM_NO_FLAGS);
                if keysym.raw() == KEY_NoSymbol {
                    keysym = Keysym::XF86_ScreenSaver;
                }
            }
            if keysym.raw() == KEY_NoSymbol {
                return Err(miette!("invalid key: {key}"));
            }
            Trigger::Keysym(keysym)
        };

        let mut modifiers = trigger.implied_modifier();
        for (modifier, spelling) in written_modifiers {
            if modifiers.contains(modifier) {
                warn!("redundant modifier `{spelling}` in keybind `{s}`");
            }

            modifiers |= modifier;
        }

        Ok(Key { trigger, modifiers })
    }
}


fn default_true() -> bool {
    true
}

impl<'de> Deserialize<'de> for SwitchAction {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum OneOrMany {
            One(String),
            Many(Vec<String>),
        }

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct SpawnTable {
            spawn: OneOrMany,
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum SwitchActionDe {
            Table(SpawnTable),
            Direct(OneOrMany),
        }

        let raw = match SwitchActionDe::deserialize(deserializer)? {
            SwitchActionDe::Table(t) => t.spawn,
            SwitchActionDe::Direct(d) => d,
        };
        let spawn = match raw {
            OneOrMany::One(s) => vec![s],
            OneOrMany::Many(v) => v,
        };
        Ok(Self { spawn })
    }
}

impl<'de> Deserialize<'de> for WorkspaceReference {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct WsRefVisitor;

        impl Visitor<'_> for WsRefVisitor {
            type Value = WorkspaceReference;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a workspace index (0..=255) or workspace name string")
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                u8::try_from(v)
                    .map(WorkspaceReference::Index)
                    .map_err(|_| E::custom(format!("workspace index {v} out of range (0..=255)")))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                u8::try_from(v)
                    .map(WorkspaceReference::Index)
                    .map_err(|_| E::custom(format!("workspace index {v} out of range (0..=255)")))
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(WorkspaceReference::Name(v.to_string()))
            }

            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(WorkspaceReference::Name(v))
            }
        }

        deserializer.deserialize_any(WsRefVisitor)
    }
}

fn parse_unit_action(name: &str) -> Option<Action> {
    match name {
        "suspend" => Some(Action::Suspend),
        "power_off_monitors" => Some(Action::PowerOffMonitors),
        "power_on_monitors" => Some(Action::PowerOnMonitors),
        "toggle_debug_tint" => Some(Action::ToggleDebugTint),
        "debug_toggle_opaque_regions" => Some(Action::DebugToggleOpaqueRegions),
        "debug_toggle_damage" => Some(Action::DebugToggleDamage),
        "toggle_touchpad" => Some(Action::ToggleTouchpad),
        "toggle_keyboard_shortcuts_inhibit" => Some(Action::ToggleKeyboardShortcutsInhibit),
        "close_window" => Some(Action::CloseWindow),
        "fullscreen_window" => Some(Action::FullscreenWindow),
        "toggle_windowed_fullscreen" => Some(Action::ToggleWindowedFullscreen),
        "set_window_fullscreen" => Some(Action::SetWindowFullscreen),
        "unset_window_fullscreen" => Some(Action::UnsetWindowFullscreen),
        "set_window_maximized_to_edges" => Some(Action::SetWindowMaximizedToEdges),
        "unset_window_maximized_to_edges" => Some(Action::UnsetWindowMaximizedToEdges),
        "set_windowed_fullscreen" => Some(Action::SetWindowedFullscreen),
        "unset_windowed_fullscreen" => Some(Action::UnsetWindowedFullscreen),
        "focus_panel_next" => Some(Action::FocusPanelNext),
        "focus_panel_previous" => Some(Action::FocusPanelPrevious),
        "focus_column_left" => Some(Action::FocusColumnLeft),
        "focus_column_right" => Some(Action::FocusColumnRight),
        "focus_column_first" => Some(Action::FocusColumnFirst),
        "focus_column_last" => Some(Action::FocusColumnLast),
        "focus_column_right_or_first" => Some(Action::FocusColumnRightOrFirst),
        "focus_column_left_or_last" => Some(Action::FocusColumnLeftOrLast),
        "focus_window_or_monitor_up" => Some(Action::FocusWindowOrMonitorUp),
        "focus_window_or_monitor_down" => Some(Action::FocusWindowOrMonitorDown),
        "focus_column_or_monitor_left" => Some(Action::FocusColumnOrMonitorLeft),
        "focus_column_or_monitor_right" => Some(Action::FocusColumnOrMonitorRight),
        "focus_window_down" => Some(Action::FocusWindowDown),
        "focus_window_up" => Some(Action::FocusWindowUp),
        "focus_window_down_or_column_left" => Some(Action::FocusWindowDownOrColumnLeft),
        "focus_window_down_or_column_right" => Some(Action::FocusWindowDownOrColumnRight),
        "focus_window_up_or_column_left" => Some(Action::FocusWindowUpOrColumnLeft),
        "focus_window_up_or_column_right" => Some(Action::FocusWindowUpOrColumnRight),
        "focus_window_or_workspace_down" => Some(Action::FocusWindowOrWorkspaceDown),
        "focus_window_or_workspace_up" => Some(Action::FocusWindowOrWorkspaceUp),
        "focus_window_top" => Some(Action::FocusWindowTop),
        "focus_window_bottom" => Some(Action::FocusWindowBottom),
        "focus_window_down_or_top" => Some(Action::FocusWindowDownOrTop),
        "focus_window_up_or_bottom" => Some(Action::FocusWindowUpOrBottom),
        "move_column_left_or_to_monitor_left" => Some(Action::MoveColumnLeftOrToMonitorLeft),
        "move_column_right_or_to_monitor_right" => Some(Action::MoveColumnRightOrToMonitorRight),
        "move_window_down_or_to_workspace_down" => Some(Action::MoveWindowDownOrToWorkspaceDown),
        "move_window_up_or_to_workspace_up" => Some(Action::MoveWindowUpOrToWorkspaceUp),
        "consume_or_expel_window_left" => Some(Action::ConsumeOrExpelWindowLeft),
        "consume_or_expel_window_right" => Some(Action::ConsumeOrExpelWindowRight),
        "consume_window_into_column" => Some(Action::ConsumeWindowIntoColumn),
        "expel_window_from_column" => Some(Action::ExpelWindowFromColumn),
        "toggle_column_tabbed_display" => Some(Action::ToggleColumnTabbedDisplay),
        "center_column" => Some(Action::CenterColumn),
        "center_window" => Some(Action::CenterWindow),
        "center_visible_columns" => Some(Action::CenterVisibleColumns),
        "move_workspace_down" => Some(Action::MoveWorkspaceDown),
        "move_workspace_up" => Some(Action::MoveWorkspaceUp),
        "unset_workspace_name" => Some(Action::UnsetWorkspaceName),
        "focus_monitor_left" => Some(Action::FocusMonitorLeft),
        "focus_monitor_right" => Some(Action::FocusMonitorRight),
        "focus_monitor_down" => Some(Action::FocusMonitorDown),
        "focus_monitor_up" => Some(Action::FocusMonitorUp),
        "focus_monitor_previous" => Some(Action::FocusMonitorPrevious),
        "focus_monitor_next" => Some(Action::FocusMonitorNext),
        "move_window_to_monitor_left" => Some(Action::MoveWindowToMonitorLeft),
        "move_window_to_monitor_right" => Some(Action::MoveWindowToMonitorRight),
        "move_window_to_monitor_down" => Some(Action::MoveWindowToMonitorDown),
        "move_window_to_monitor_up" => Some(Action::MoveWindowToMonitorUp),
        "move_window_to_monitor_previous" => Some(Action::MoveWindowToMonitorPrevious),
        "move_window_to_monitor_next" => Some(Action::MoveWindowToMonitorNext),
        "move_column_to_monitor_left" => Some(Action::MoveColumnToMonitorLeft),
        "move_column_to_monitor_right" => Some(Action::MoveColumnToMonitorRight),
        "move_column_to_monitor_down" => Some(Action::MoveColumnToMonitorDown),
        "move_column_to_monitor_up" => Some(Action::MoveColumnToMonitorUp),
        "move_column_to_monitor_previous" => Some(Action::MoveColumnToMonitorPrevious),
        "move_column_to_monitor_next" => Some(Action::MoveColumnToMonitorNext),
        "reset_window_height" => Some(Action::ResetWindowHeight),
        "switch_preset_column_width" => Some(Action::SwitchPresetColumnWidth),
        "switch_preset_column_width_back" => Some(Action::SwitchPresetColumnWidthBack),
        "switch_preset_window_width" => Some(Action::SwitchPresetWindowWidth),
        "switch_preset_window_width_back" => Some(Action::SwitchPresetWindowWidthBack),
        "switch_preset_window_height" => Some(Action::SwitchPresetWindowHeight),
        "switch_preset_window_height_back" => Some(Action::SwitchPresetWindowHeightBack),
        "maximize_column" => Some(Action::MaximizeColumn),
        "maximize_window_to_edges" => Some(Action::MaximizeWindowToEdges),
        "expand_column_to_available_width" => Some(Action::ExpandColumnToAvailableWidth),
        "show_hotkey_overlay" => Some(Action::ShowHotkeyOverlay),
        "move_workspace_to_monitor_left" => Some(Action::MoveWorkspaceToMonitorLeft),
        "move_workspace_to_monitor_right" => Some(Action::MoveWorkspaceToMonitorRight),
        "move_workspace_to_monitor_down" => Some(Action::MoveWorkspaceToMonitorDown),
        "move_workspace_to_monitor_up" => Some(Action::MoveWorkspaceToMonitorUp),
        "move_workspace_to_monitor_previous" => Some(Action::MoveWorkspaceToMonitorPrevious),
        "move_workspace_to_monitor_next" => Some(Action::MoveWorkspaceToMonitorNext),
        "toggle_window_floating" => Some(Action::ToggleWindowFloating),
        "toggle_window_pinned" => Some(Action::ToggleWindowPinned),
        "move_window_to_scratchpad" => Some(Action::MoveWindowToScratchpad),
        "toggle_scratchpad" => Some(Action::ToggleScratchpad),
        "move_window_to_floating" => Some(Action::MoveWindowToFloating),
        "move_window_to_tiling" => Some(Action::MoveWindowToTiling),
        "focus_floating" => Some(Action::FocusFloating),
        "focus_tiling" => Some(Action::FocusTiling),
        "switch_focus_between_floating_and_tiling" => Some(Action::SwitchFocusBetweenFloatingAndTiling),
        "toggle_window_rule_opacity" => Some(Action::ToggleWindowRuleOpacity),
        "set_dynamic_cast_window" => Some(Action::SetDynamicCastWindow),
        "clear_dynamic_cast_target" => Some(Action::ClearDynamicCastTarget),
        "toggle_overview" => Some(Action::ToggleOverview),
        "open_overview" => Some(Action::OpenOverview),
        "close_overview" => Some(Action::CloseOverview),
        _ => None,
    }
}

fn parse_action_no_arg(raw_name: &str) -> Result<Action, String> {
    let name = raw_name.replace('-', "_");
    if let Some(act) = parse_unit_action(&name) {
        return Ok(act);
    }
    match name.as_str() {
        "quit" => Ok(Action::Quit(false)),
        "do_screen_transition" => Ok(Action::DoScreenTransition(None)),
        "screenshot" => Ok(Action::Screenshot(true, true, None)),
        "screenshot_screen" => Ok(Action::ScreenshotScreen(true, true, true, None)),
        "screenshot_window" => Ok(Action::ScreenshotWindow(true, false, true, None)),
        "focus_window_previous" => Ok(Action::FocusWindowPrevious(
            MruScope::default(),
            MruFilter::default(),
        )),
        "move_column_left" => Ok(Action::MoveColumnLeft(true)),
        "move_column_right" => Ok(Action::MoveColumnRight(true)),
        "move_column_to_first" => Ok(Action::MoveColumnToFirst(true)),
        "move_column_to_last" => Ok(Action::MoveColumnToLast(true)),
        "move_window_down" => Ok(Action::MoveWindowDown(true)),
        "move_window_up" => Ok(Action::MoveWindowUp(true)),
        "swap_window_left" => Ok(Action::SwapWindowLeft(true)),
        "swap_window_right" => Ok(Action::SwapWindowRight(true)),
        "focus_workspace_down" => Ok(Action::FocusWorkspaceDown(false)),
        "focus_workspace_up" => Ok(Action::FocusWorkspaceUp(false)),
        "focus_workspace_previous" => Ok(Action::FocusWorkspacePrevious(false)),
        "move_window_to_workspace_down" => Ok(Action::MoveWindowToWorkspaceDown(true)),
        "move_window_to_workspace_up" => Ok(Action::MoveWindowToWorkspaceUp(true)),
        "move_window_to_new_workspace_below" => Ok(Action::MoveWindowToNewWorkspaceBelow(None, true)),
        "move_window_to_new_workspace_above" => Ok(Action::MoveWindowToNewWorkspaceAbove(None, true)),
        "move_column_to_new_workspace_below" => Ok(Action::MoveColumnToNewWorkspaceBelow(None, true)),
        "move_column_to_new_workspace_above" => Ok(Action::MoveColumnToNewWorkspaceAbove(None, true)),
        "move_column_to_workspace_down" => Ok(Action::MoveColumnToWorkspaceDown(true)),
        "move_column_to_workspace_up" => Ok(Action::MoveColumnToWorkspaceUp(true)),
        "set_dynamic_cast_monitor" => Ok(Action::SetDynamicCastMonitor(None)),
        "change_vt"
        | "spawn"
        | "spawn_sh"
        | "focus_window_in_column"
        | "focus_column"
        | "move_column_to_index"
        | "set_column_display"
        | "focus_workspace"
        | "move_window_to_workspace"
        | "move_column_to_workspace"
        | "move_workspace_to_index"
        | "move_workspace_to_monitor"
        | "set_workspace_name"
        | "focus_monitor"
        | "move_window_to_monitor"
        | "move_column_to_monitor"
        | "set_window_width"
        | "set_window_height"
        | "set_column_width"
        | "switch_layout" => Err(format!("action `{raw_name}` requires an argument")),
        _ => Err(format!("unknown action `{raw_name}`")),
    }
}

/// Deserializes `true`, `nil`/`()`, or an empty table `{}` for actions taking no parameters.
struct UnitActionArg;

impl<'de> Deserialize<'de> for UnitActionArg {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = UnitActionArg;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("true or an empty table {}")
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                if v {
                    Ok(UnitActionArg)
                } else {
                    Err(E::custom("action value cannot be false"))
                }
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(UnitActionArg)
            }
            fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(UnitActionArg)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                if seq.next_element::<de::IgnoredAny>()?.is_none() {
                    Ok(UnitActionArg)
                } else {
                    Err(de::Error::custom("this action takes no arguments"))
                }
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                if let Some(k) = map.next_key::<String>()? {
                    Err(de::Error::custom(format!(
                        "this action takes no arguments (unexpected field `{k}`)"
                    )))
                } else {
                    Ok(UnitActionArg)
                }
            }
        }
        deserializer.deserialize_any(V)
    }
}

fn deserialize_opt_table<'de, T, D>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    struct OptTableVisitor<T>(std::marker::PhantomData<T>);
    impl<'de, T: Default + Deserialize<'de>> Visitor<'de> for OptTableVisitor<T> {
        type Value = T;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("true or an options table")
        }
        fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
            if v {
                Ok(T::default())
            } else {
                Err(E::custom("action value cannot be false"))
            }
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(T::default())
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(T::default())
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            if seq.next_element::<de::IgnoredAny>()?.is_none() {
                Ok(T::default())
            } else {
                Err(de::Error::custom("expected true or an options table"))
            }
        }
        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
            T::deserialize(de::value::MapAccessDeserializer::new(map))
        }
    }
    deserializer.deserialize_any(OptTableVisitor(std::marker::PhantomData))
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct QuitArgs {
    #[serde(alias = "skip-confirmation")]
    skip_confirmation: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FocusOptArgs {
    #[serde(default = "default_true")]
    focus: bool,
}

impl Default for FocusOptArgs {
    fn default() -> Self {
        Self { focus: true }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct SkipAnimOptArgs {
    #[serde(alias = "skip-animation")]
    skip_animation: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScreenshotArgs {
    #[serde(default = "default_true", alias = "show-pointer")]
    show_pointer: bool,
    #[serde(default = "default_true", alias = "send-notification")]
    send_notification: bool,
}

impl Default for ScreenshotArgs {
    fn default() -> Self {
        Self {
            show_pointer: true,
            send_notification: true,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScreenshotScreenArgs {
    #[serde(default = "default_true", alias = "write-to-disk")]
    write_to_disk: bool,
    #[serde(default = "default_true", alias = "show-pointer")]
    show_pointer: bool,
    #[serde(default = "default_true", alias = "send-notification")]
    send_notification: bool,
}

impl Default for ScreenshotScreenArgs {
    fn default() -> Self {
        Self {
            write_to_disk: true,
            show_pointer: true,
            send_notification: true,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScreenshotWindowArgs {
    #[serde(default = "default_true", alias = "write-to-disk")]
    write_to_disk: bool,
    #[serde(default, alias = "show-pointer")]
    show_pointer: bool,
    #[serde(default = "default_true", alias = "send-notification")]
    send_notification: bool,
}

impl Default for ScreenshotWindowArgs {
    fn default() -> Self {
        Self {
            write_to_disk: true,
            show_pointer: false,
            send_notification: true,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct FocusWindowPreviousArgs {
    scope: MruScope,
    filter: MruFilter,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct DoScreenTransitionArgs {
    #[serde(alias = "delay-ms")]
    delay_ms: Option<u16>,
}

struct ActionArgSeed<'a>(&'a str);

impl<'de> DeserializeSeed<'de> for ActionArgSeed<'_> {
    type Value = Action;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        let raw_name = self.0;
        let name = raw_name.replace('-', "_");

        if let Some(act) = parse_unit_action(&name) {
            let _ = UnitActionArg::deserialize(deserializer)?;
            return Ok(act);
        }

        match name.as_str() {
            "quit" => {
                let args: QuitArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::Quit(args.skip_confirmation))
            }
            "change_vt" => Ok(Action::ChangeVt(u8::deserialize(deserializer)?)),
            "spawn" => {
                #[derive(Deserialize)]
                #[serde(untagged)]
                enum SpawnArg {
                    One(String),
                    Many(Vec<String>),
                }
                let cmd = match SpawnArg::deserialize(deserializer)? {
                    SpawnArg::One(s) => vec![s],
                    SpawnArg::Many(v) => v,
                };
                Ok(Action::Spawn(cmd))
            }
            "spawn_sh" => Ok(Action::SpawnSh(String::deserialize(deserializer)?)),
            "do_screen_transition" => {
                struct V;
                impl<'de> Visitor<'de> for V {
                    type Value = Option<u16>;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("true, a delay_ms integer, or { delay_ms = ... }")
                    }
                    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                        if v { Ok(None) } else { Err(E::custom("action value cannot be false")) }
                    }
                    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                        u16::try_from(v).map(Some).map_err(E::custom)
                    }
                    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                        u16::try_from(v).map(Some).map_err(E::custom)
                    }
                    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                        if seq.next_element::<de::IgnoredAny>()?.is_none() {
                            Ok(None)
                        } else {
                            Err(de::Error::custom("expected true, integer, or { delay_ms = ... }"))
                        }
                    }
                    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                        let t = DoScreenTransitionArgs::deserialize(
                            de::value::MapAccessDeserializer::new(map),
                        )?;
                        Ok(t.delay_ms)
                    }
                }
                Ok(Action::DoScreenTransition(deserializer.deserialize_any(V)?))
            }
            "screenshot" => {
                let args: ScreenshotArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::Screenshot(
                    args.show_pointer,
                    args.send_notification,
                    None,
                ))
            }
            "screenshot_screen" => {
                let args: ScreenshotScreenArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::ScreenshotScreen(
                    args.write_to_disk,
                    args.show_pointer,
                    args.send_notification,
                    None,
                ))
            }
            "screenshot_window" => {
                let args: ScreenshotWindowArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::ScreenshotWindow(
                    args.write_to_disk,
                    args.show_pointer,
                    args.send_notification,
                    None,
                ))
            }
            "focus_window_in_column" => {
                Ok(Action::FocusWindowInColumn(u8::deserialize(deserializer)?))
            }
            "focus_window_previous" => {
                let args: FocusWindowPreviousArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::FocusWindowPrevious(args.scope, args.filter))
            }
            "focus_column" => Ok(Action::FocusColumn(usize::deserialize(deserializer)?)),
            "move_column_left" => {
                let args: FocusOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::MoveColumnLeft(args.focus))
            }
            "move_column_right" => {
                let args: FocusOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::MoveColumnRight(args.focus))
            }
            "move_column_to_first" => {
                let args: FocusOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::MoveColumnToFirst(args.focus))
            }
            "move_column_to_last" => {
                let args: FocusOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::MoveColumnToLast(args.focus))
            }
            "move_column_to_index" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct MoveIdxTable {
                    index: usize,
                    #[serde(default = "default_true")]
                    focus: bool,
                }
                #[derive(Deserialize)]
                #[serde(untagged)]
                enum MoveIdxArg {
                    Index(usize),
                    Table(MoveIdxTable),
                }
                match MoveIdxArg::deserialize(deserializer)? {
                    MoveIdxArg::Index(i) => Ok(Action::MoveColumnToIndex(i, true)),
                    MoveIdxArg::Table(t) => Ok(Action::MoveColumnToIndex(t.index, t.focus)),
                }
            }
            "move_window_down" => {
                let args: FocusOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::MoveWindowDown(args.focus))
            }
            "move_window_up" => {
                let args: FocusOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::MoveWindowUp(args.focus))
            }
            "swap_window_left" => {
                let args: FocusOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::SwapWindowLeft(args.focus))
            }
            "swap_window_right" => {
                let args: FocusOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::SwapWindowRight(args.focus))
            }
            "set_column_display" => {
                let s = String::deserialize(deserializer)?;
                let display = s.parse::<ColumnDisplay>().map_err(de::Error::custom)?;
                Ok(Action::SetColumnDisplay(display))
            }
            "focus_workspace_down" => {
                let args: SkipAnimOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::FocusWorkspaceDown(args.skip_animation))
            }
            "focus_workspace_up" => {
                let args: SkipAnimOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::FocusWorkspaceUp(args.skip_animation))
            }
            "focus_workspace_previous" => {
                let args: SkipAnimOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::FocusWorkspacePrevious(args.skip_animation))
            }
            "focus_workspace" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct FocusWsTable {
                    #[serde(alias = "workspace")]
                    reference: WorkspaceReference,
                    #[serde(default, alias = "skip-animation")]
                    skip_animation: bool,
                }
                #[derive(Deserialize)]
                #[serde(untagged)]
                enum FocusWsArg {
                    Ref(WorkspaceReference),
                    Table(FocusWsTable),
                }
                match FocusWsArg::deserialize(deserializer)? {
                    FocusWsArg::Ref(r) => Ok(Action::FocusWorkspace(r, false)),
                    FocusWsArg::Table(t) => Ok(Action::FocusWorkspace(t.reference, t.skip_animation)),
                }
            }
            "move_window_to_workspace_down" => {
                let args: FocusOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::MoveWindowToWorkspaceDown(args.focus))
            }
            "move_window_to_workspace_up" => {
                let args: FocusOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::MoveWindowToWorkspaceUp(args.focus))
            }
            "move_window_to_workspace" | "move_column_to_workspace" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct MoveWsTable {
                    #[serde(alias = "workspace")]
                    reference: WorkspaceReference,
                    #[serde(default = "default_true")]
                    focus: bool,
                }
                #[derive(Deserialize)]
                #[serde(untagged)]
                enum MoveWsArg {
                    Ref(WorkspaceReference),
                    Table(MoveWsTable),
                }
                let (r, focus) = match MoveWsArg::deserialize(deserializer)? {
                    MoveWsArg::Ref(r) => (r, true),
                    MoveWsArg::Table(t) => (t.reference, t.focus),
                };
                if name == "move_window_to_workspace" {
                    Ok(Action::MoveWindowToWorkspace(r, focus))
                } else {
                    Ok(Action::MoveColumnToWorkspace(r, focus))
                }
            }
            "move_window_to_new_workspace_below"
            | "move_window_to_new_workspace_above"
            | "move_column_to_new_workspace_below"
            | "move_column_to_new_workspace_above" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct MoveNewWsTable {
                    #[serde(default, alias = "workspace")]
                    reference: Option<WorkspaceReference>,
                    #[serde(default = "default_true")]
                    focus: bool,
                }
                struct V;
                impl<'de> Visitor<'de> for V {
                    type Value = (Option<WorkspaceReference>, bool);
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("true, workspace reference, or { reference = ..., focus = ... }")
                    }
                    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                        if v { Ok((None, true)) } else { Err(E::custom("action value cannot be false")) }
                    }
                    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                        u8::try_from(v)
                            .map(|i| (Some(WorkspaceReference::Index(i)), true))
                            .map_err(|_| E::custom(format!("workspace index {v} out of range (0..=255)")))
                    }
                    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                        u8::try_from(v)
                            .map(|i| (Some(WorkspaceReference::Index(i)), true))
                            .map_err(|_| E::custom(format!("workspace index {v} out of range (0..=255)")))
                    }
                    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                        Ok((Some(WorkspaceReference::Name(v.to_string())), true))
                    }
                    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                        if seq.next_element::<de::IgnoredAny>()?.is_none() {
                            Ok((None, true))
                        } else {
                            Err(de::Error::custom("expected true, workspace reference, or table"))
                        }
                    }
                    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                        let t = MoveNewWsTable::deserialize(de::value::MapAccessDeserializer::new(map))?;
                        Ok((t.reference, t.focus))
                    }
                }
                let (r, focus) = deserializer.deserialize_any(V)?;
                match name.as_str() {
                    "move_window_to_new_workspace_below" => Ok(Action::MoveWindowToNewWorkspaceBelow(r, focus)),
                    "move_window_to_new_workspace_above" => Ok(Action::MoveWindowToNewWorkspaceAbove(r, focus)),
                    "move_column_to_new_workspace_below" => Ok(Action::MoveColumnToNewWorkspaceBelow(r, focus)),
                    "move_column_to_new_workspace_above" => Ok(Action::MoveColumnToNewWorkspaceAbove(r, focus)),
                    _ => unreachable!(),
                }
            }
            "move_column_to_workspace_down" => {
                let args: FocusOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::MoveColumnToWorkspaceDown(args.focus))
            }
            "move_column_to_workspace_up" => {
                let args: FocusOptArgs = deserialize_opt_table(deserializer)?;
                Ok(Action::MoveColumnToWorkspaceUp(args.focus))
            }
            "move_workspace_to_index" => {
                Ok(Action::MoveWorkspaceToIndex(usize::deserialize(deserializer)?))
            }
            "move_workspace_to_monitor" => {
                Ok(Action::MoveWorkspaceToMonitor(String::deserialize(deserializer)?))
            }
            "set_workspace_name" => {
                Ok(Action::SetWorkspaceName(String::deserialize(deserializer)?))
            }
            "focus_monitor" => Ok(Action::FocusMonitor(String::deserialize(deserializer)?)),
            "move_window_to_monitor" => {
                Ok(Action::MoveWindowToMonitor(String::deserialize(deserializer)?))
            }
            "move_column_to_monitor" => {
                Ok(Action::MoveColumnToMonitor(String::deserialize(deserializer)?))
            }
            "set_window_width" => {
                let s = String::deserialize(deserializer)?;
                Ok(Action::SetWindowWidth(
                    s.parse::<SizeChange>().map_err(de::Error::custom)?,
                ))
            }
            "set_window_height" => {
                let s = String::deserialize(deserializer)?;
                Ok(Action::SetWindowHeight(
                    s.parse::<SizeChange>().map_err(de::Error::custom)?,
                ))
            }
            "set_column_width" => {
                let s = String::deserialize(deserializer)?;
                Ok(Action::SetColumnWidth(
                    s.parse::<SizeChange>().map_err(de::Error::custom)?,
                ))
            }
            "switch_layout" => {
                #[derive(Deserialize)]
                #[serde(untagged)]
                enum LayoutArg {
                    Str(String),
                    Idx(u8),
                }
                let target = match LayoutArg::deserialize(deserializer)? {
                    LayoutArg::Str(s) => s.parse::<LayoutSwitchTarget>().map_err(de::Error::custom)?,
                    LayoutArg::Idx(i) => i.to_string().parse::<LayoutSwitchTarget>().map_err(de::Error::custom)?,
                };
                Ok(Action::SwitchLayout(target))
            }
            "set_dynamic_cast_monitor" => {
                #[derive(Default, Deserialize)]
                #[serde(default, deny_unknown_fields)]
                struct CastMonTable {
                    output: Option<String>,
                }
                struct V;
                impl<'de> Visitor<'de> for V {
                    type Value = Option<String>;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("true, an output name string, or { output = ... }")
                    }
                    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                        if v { Ok(None) } else { Err(E::custom("action value cannot be false")) }
                    }
                    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                        Ok(Some(v.to_string()))
                    }
                    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                        if seq.next_element::<de::IgnoredAny>()?.is_none() {
                            Ok(None)
                        } else {
                            Err(de::Error::custom("expected true, output string, or table"))
                        }
                    }
                    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                        let t = CastMonTable::deserialize(de::value::MapAccessDeserializer::new(map))?;
                        Ok(t.output)
                    }
                }
                Ok(Action::SetDynamicCastMonitor(deserializer.deserialize_any(V)?))
            }
            _ => Err(de::Error::custom(format!("unknown action `{raw_name}`"))),
        }
    }
}

impl<'de> Deserialize<'de> for Action {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ActionVisitor;

        impl<'de> Visitor<'de> for ActionVisitor {
            type Value = Action;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an action name string or single-entry action table")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                parse_action_no_arg(v).map_err(E::custom)
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let Some(key) = map.next_key::<String>()? else {
                    return Err(de::Error::custom("expected an action"));
                };
                let action = map.next_value_seed(ActionArgSeed(&key))?;
                if let Some(extra) = map.next_key::<String>()? {
                    return Err(de::Error::custom(format!(
                        "only one action is allowed (unexpected extra key `{extra}`)"
                    )));
                }
                Ok(action)
            }
        }

        deserializer.deserialize_any(ActionVisitor)
    }
}

fn deserialize_opt_overlay_title<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum TitleDe {
        Str(String),
        Bool(bool),
    }

    match Option::<TitleDe>::deserialize(deserializer)? {
        None => Ok(None),
        Some(TitleDe::Bool(false)) => Ok(Some(None)),
        Some(TitleDe::Str(s)) => Ok(Some(Some(s))),
        Some(TitleDe::Bool(true)) => Err(de::Error::custom(
            "hotkey_overlay_title must be a string or false to hide",
        )),
    }
}

struct BindValueSeed {
    key: Key,
    key_str: String,
}

impl<'de> DeserializeSeed<'de> for BindValueSeed {
    type Value = Bind;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        struct BindVisitor {
            key: Key,
            key_str: String,
        }

        impl<'de> Visitor<'de> for BindVisitor {
            type Value = Bind;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an action name string or a bind table")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                let action = parse_action_no_arg(v).map_err(E::custom)?;
                let allow_inhibiting = !matches!(action, Action::ToggleKeyboardShortcutsInhibit);
                Ok(Bind {
                    key: self.key,
                    action: BoundAction::Press(action),
                    repeat: true,
                    pass_through: None,
                    cooldown: None,
                    allow_when_locked: false,
                    allow_inhibiting,
                    hotkey_overlay_title: None,
                })
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut repeat: Option<bool> = None;
                let mut pass_through: Option<bool> = None;
                let mut cooldown: Option<Duration> = None;
                let mut allow_when_locked = false;
                let mut allow_when_locked_set = false;
                let mut allow_inhibiting = true;
                let mut hotkey_overlay_title: Option<Option<String>> = None;

                let mut direct_action: Option<Action> = None;
                let mut press_action: Option<Action> = None;
                let mut release_action: Option<Action> = None;

                while let Some(field) = map.next_key::<String>()? {
                    match field.as_str() {
                        "repeat" | "key_repeat" => {
                            repeat = Some(map.next_value()?);
                        }
                        "pass_through" | "pass-through" => {
                            let val: bool = map.next_value()?;
                            if !self.key.trigger.is_keyboard() {
                                return Err(de::Error::custom(
                                    "pass_through is only supported for keyboard binds",
                                ));
                            }
                            pass_through = Some(val);
                        }
                        "cooldown_ms" | "cooldown-ms" => {
                            let ms: u64 = map.next_value()?;
                            cooldown = Some(Duration::from_millis(ms));
                        }
                        "allow_when_locked" | "allow-when-locked" => {
                            allow_when_locked = map.next_value()?;
                            allow_when_locked_set = true;
                        }
                        "allow_inhibiting" | "allow-inhibiting" => {
                            allow_inhibiting = map.next_value()?;
                        }
                        "hotkey_overlay_title" | "hotkey-overlay-title" => {
                            struct TitleSeed;
                            impl<'de> DeserializeSeed<'de> for TitleSeed {
                                type Value = Option<Option<String>>;
                                fn deserialize<D: Deserializer<'de>>(
                                    self,
                                    d: D,
                                ) -> Result<Self::Value, D::Error> {
                                    deserialize_opt_overlay_title(d)
                                }
                            }
                            hotkey_overlay_title = map.next_value_seed(TitleSeed)?;
                        }
                        "press" => {
                            if direct_action.is_some() {
                                return Err(de::Error::custom(
                                    "cannot mix direct actions with press/release sections",
                                ));
                            }
                            if press_action.is_some() {
                                return Err(de::Error::custom("duplicate `press` section"));
                            }
                            press_action = Some(map.next_value::<Action>()?);
                        }
                        "release" => {
                            if direct_action.is_some() {
                                return Err(de::Error::custom(
                                    "cannot mix direct actions with press/release sections",
                                ));
                            }
                            if release_action.is_some() {
                                return Err(de::Error::custom("duplicate `release` section"));
                            }
                            release_action = Some(map.next_value::<Action>()?);
                        }
                        "action" => {
                            if press_action.is_some() || release_action.is_some() {
                                return Err(de::Error::custom(
                                    "cannot mix direct actions with press/release sections",
                                ));
                            }
                            if direct_action.is_some() {
                                return Err(de::Error::custom(
                                    "only one action is allowed per keybind",
                                ));
                            }
                            direct_action = Some(map.next_value::<Action>()?);
                        }
                        action_name => {
                            if press_action.is_some() || release_action.is_some() {
                                return Err(de::Error::custom(
                                    "cannot mix direct actions with press/release sections",
                                ));
                            }
                            if direct_action.is_some() {
                                return Err(de::Error::custom(
                                    "only one action is allowed per keybind",
                                ));
                            }
                            direct_action =
                                Some(map.next_value_seed(ActionArgSeed(action_name))?);
                        }
                    }
                }

                let press_action = press_action.or(direct_action);

                if release_action.is_some() && self.key.trigger.is_scroll() {
                    return Err(de::Error::custom(
                        "release sections are not supported for scroll binds",
                    ));
                }

                if repeat == Some(true) && press_action.is_none() && release_action.is_some() {
                    return Err(de::Error::custom("release-only binds cannot repeat"));
                }

                if allow_when_locked_set {
                    for act in press_action.iter().chain(release_action.iter()) {
                        if !matches!(act, Action::Spawn(_) | Action::SpawnSh(_)) {
                            return Err(de::Error::custom(
                                "allow_when_locked can only be set on spawn binds",
                            ));
                        }
                    }
                }

                if matches!(press_action, Some(Action::ToggleKeyboardShortcutsInhibit))
                    || matches!(release_action, Some(Action::ToggleKeyboardShortcutsInhibit))
                {
                    allow_inhibiting = false;
                }

                let repeat = repeat.unwrap_or_else(|| release_action.is_none());

                let action = match (press_action, release_action) {
                    (Some(press), Some(release)) => BoundAction::Both { press, release },
                    (Some(press), None) => BoundAction::Press(press),
                    (None, Some(release)) => BoundAction::Release(release),
                    (None, None) => {
                        return Err(de::Error::custom(format!(
                            "expected an action for keybind `{}`",
                            self.key_str
                        )));
                    }
                };

                Ok(Bind {
                    key: self.key,
                    action,
                    repeat,
                    pass_through,
                    cooldown,
                    allow_when_locked,
                    allow_inhibiting,
                    hotkey_overlay_title,
                })
            }
        }

        deserializer.deserialize_any(BindVisitor {
            key: self.key,
            key_str: self.key_str,
        })
    }
}

impl<'de> Deserialize<'de> for Binds {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BindsVisitor;

        impl<'de> Visitor<'de> for BindsVisitor {
            type Value = Binds;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a table mapping keybind strings to actions")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                if seq.next_element::<de::IgnoredAny>()?.is_none() {
                    Ok(Binds(Vec::new()))
                } else {
                    Err(de::Error::custom(
                        "binds must be a table mapping keybind strings to actions",
                    ))
                }
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut binds: Vec<Bind> = Vec::new();
                while let Some(key_str) = map.next_key::<String>()? {
                    let key = key_str.parse::<Key>().map_err(|e| {
                        de::Error::custom(format!("invalid keybind `{key_str}`: {e}"))
                    })?;
                    let bind = map.next_value_seed(BindValueSeed {
                        key,
                        key_str: key_str.clone(),
                    })?;

                    if let Some(prev) = binds.iter().find(|prev| prev.key.conflicts_with(&bind.key))
                    {
                        return Err(de::Error::custom(if prev.key == bind.key {
                            format!("duplicate keybind `{key_str}`")
                        } else {
                            format!("conflicting keybind `{key_str}`")
                        }));
                    }

                    binds.push(bind);
                }
                Ok(Binds(binds))
            }
        }

        deserializer.deserialize_any(BindsVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_xf86_screensaver() {
        assert_eq!(
            "XF86ScreenSaver".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::XF86_ScreenSaver),
                modifiers: Modifiers::empty(),
            },
        );
        assert_eq!(
            "XF86Screensaver".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::XF86_Screensaver),
                modifiers: Modifiers::empty(),
            }
        );
        assert_eq!(
            "xf86screensaver".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::XF86_ScreenSaver),
                modifiers: Modifiers::empty(),
            }
        );

        // And now with the auto-prepended XF86 prefix.
        assert_eq!(
            "ScreenSaver".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::XF86_ScreenSaver),
                modifiers: Modifiers::empty(),
            },
        );
        assert_eq!(
            "Screensaver".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::XF86_Screensaver),
                modifiers: Modifiers::empty(),
            }
        );
        assert_eq!(
            "screensaver".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::XF86_ScreenSaver),
                modifiers: Modifiers::empty(),
            }
        );
    }

    #[test]
    fn parse_iso_level_shifts() {
        assert_eq!(
            "ISO_Level3_Shift+A".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::a),
                modifiers: Modifiers::ISO_LEVEL3_SHIFT
            },
        );
        assert_eq!(
            "Mod5+A".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::a),
                modifiers: Modifiers::ISO_LEVEL3_SHIFT
            },
        );

        assert_eq!(
            "ISO_Level5_Shift+A".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::a),
                modifiers: Modifiers::ISO_LEVEL5_SHIFT
            },
        );
        assert_eq!(
            "Mod3+A".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::a),
                modifiers: Modifiers::ISO_LEVEL5_SHIFT
            },
        );
    }

    #[test]
    fn parse_bare_modifier_spellings() {
        // Each modifier can be spelled with its canonical name or an alias. A bare modifier key
        // parses to `Trigger::Modifier`.
        for (text, modifier) in [
            ("Ctrl", ModKey::Ctrl),
            ("Control", ModKey::Ctrl),
            ("Shift", ModKey::Shift),
            ("Alt", ModKey::Alt),
            ("Super", ModKey::Super),
            ("Win", ModKey::Super),
            ("Mod5", ModKey::IsoLevel3Shift),
            ("ISO_Level3_Shift", ModKey::IsoLevel3Shift),
            ("Mod3", ModKey::IsoLevel5Shift),
            ("ISO_Level5_Shift", ModKey::IsoLevel5Shift),
        ] {
            assert_eq!(
                text.parse::<Key>().unwrap(),
                Key {
                    trigger: Trigger::Modifier(modifier),
                    modifiers: modifier.to_modifiers(),
                },
                "parsing `{text}`",
            );
        }
    }

    #[test]
    fn parse_mod_as_trigger() {
        // The mod key keeps its own trigger, which is resolved to a real modifier at runtime.
        assert_eq!(
            "Mod".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::CompositorMod,
                modifiers: Modifiers::COMPOSITOR,
            },
        );

        // It can also be used together with other held modifiers.
        assert_eq!(
            "Ctrl+Mod".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::CompositorMod,
                modifiers: Modifiers::CTRL | Modifiers::COMPOSITOR,
            },
        );

        // `Mod` also works as a held modifier of another trigger.
        assert_eq!(
            "Mod+Control_L".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::Control_L),
                modifiers: Modifiers::COMPOSITOR | Modifiers::CTRL,
            },
        );
    }

    #[test]
    fn parse_multi_modifier_triggers() {
        // A modifier key as the trigger with another held modifier, either spelled as the modifier
        // itself or as its keysym.
        assert_eq!(
            "Ctrl+Alt".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Modifier(ModKey::Alt),
                modifiers: Modifiers::CTRL | Modifiers::ALT,
            },
        );
        assert_eq!(
            "Ctrl+Alt_L".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::Alt_L),
                modifiers: Modifiers::CTRL | Modifiers::ALT,
            },
        );
    }

    #[test]
    fn parse_normalizes_redundant_modifiers() {
        let key = |text: &str| text.parse::<Key>().unwrap();

        // Modifier triggers can be written with or without the redundant modifier.
        assert_eq!(key("Alt+Alt_L"), key("Alt_L"));
        assert_eq!(key("Alt+Alt_R"), key("Alt_R"));
        assert_eq!(key("Alt+Alt"), key("Alt"));
        assert_eq!(key("Alt+Alt+Alt_L"), key("Alt_L"));
        assert_eq!(key("Ctrl+Shift+Control_L"), key("Shift+Control_L"));
        assert_eq!(key("Mod+Mod"), key("Mod"));

        // Duplicate modifiers are fine with non-modifier triggers.
        assert_eq!(key("Alt+Alt+Q"), key("Alt+Q"));
        assert_eq!(key("Mod+Mod+Q"), key("Mod+Q"));

        // Still works if spelled differently.
        assert_eq!(key("Ctrl+Control+Q"), key("Ctrl+Q"));
        assert_eq!(key("Super+Win+Q"), key("Super+Q"));
    }

    #[test]
    fn parse_modifier_trigger_includes_implied_modifier() {
        // The modifier that the trigger implies is part of the key.
        assert_eq!(
            "Alt_L".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Keysym(Keysym::Alt_L),
                modifiers: Modifiers::ALT,
            },
        );
        assert_eq!(
            "Alt+Alt".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::Modifier(ModKey::Alt),
                modifiers: Modifiers::ALT,
            },
        );
        // `Mod` is only resolved at runtime, so no trigger implies it.
        assert_eq!(
            "Alt+Mod".parse::<Key>().unwrap(),
            Key {
                trigger: Trigger::CompositorMod,
                modifiers: Modifiers::ALT | Modifiers::COMPOSITOR,
            },
        );
    }

    #[test]
    fn key_conflicts() {
        let key = |text: &str| text.parse::<Key>().unwrap();

        // Alt_L and Alt_R conflict with Alt, and vice versa.
        let alt = key("Alt");
        let alt_l = key("Alt_L");
        let alt_r = key("Alt_R");
        assert!(alt.conflicts_with(&alt_l));
        assert!(alt.conflicts_with(&alt_r));
        assert!(alt_l.conflicts_with(&alt));
        assert!(alt_r.conflicts_with(&alt));

        // The left and right keysyms are different keys.
        assert!(!alt_l.conflicts_with(&alt_r));

        // Different modifiers mean different binds, even for the same trigger.
        assert!(!alt.conflicts_with(&key("Ctrl+Alt_L")));

        // Non-overlapping triggers don't conflict, even with the same modifiers.
        assert!(!key("Mod+Q").conflicts_with(&key("Mod+L")));
        assert!(!key("Q").conflicts_with(&key("Ctrl")));

        // Identical keys are duplicates.
        assert!(key("Q").conflicts_with(&key("Q")));
        assert!(alt.conflicts_with(&alt));

        // The compositor mod key is only resolved at runtime, so `Mod` isn't compared against the
        // mod key's own spellings.
        let compositor_mod = key("Mod");
        assert!(!compositor_mod.conflicts_with(&key("Super_L")));
        assert!(!compositor_mod.conflicts_with(&key("Super")));

        // Generic-modifier-only keys are order-independent.
        assert!(key("Ctrl+Alt").conflicts_with(&key("Alt+Ctrl")));
        assert!(key("Mod+Shift+Alt").conflicts_with(&key("Shift+Alt+Mod")));
        assert!(key("Ctrl+Alt").conflicts_with(&key("Alt+Control_L")));
        assert!(key("Ctrl+Alt_L").conflicts_with(&key("Alt+Ctrl")));

        assert!(!key("Ctrl+Alt").conflicts_with(&key("Ctrl+Alt+A")));
    }

    #[test]
    fn null_byte() {
        // Shouldn't panic.
        let _ = "W\0".parse::<Key>();
    }
}
