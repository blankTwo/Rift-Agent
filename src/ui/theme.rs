use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::{hsla, px, rgb, App, Hsla, Pixels};

pub const TITLEBAR_HEIGHT: f32 = 42.0;
pub const SIDEBAR_WIDTH: f32 = 272.0;
pub const INSPECTOR_WIDTH: f32 = 380.0;
pub const CHAT_MAX_WIDTH: f32 = 860.0;

/// Synchronize `gpui_kit::component::Theme` to Dark or Light mode,
/// setting a crisp primary-accent caret.
pub fn apply_theme_mode(dark: bool, cx: &mut App) {
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
    let palette = PiPalette::from_mode(dark);
    Theme::global_mut(cx).caret = palette.accent;
}

/// Returns `true` when the active GPUI Kit theme is Dark mode.
pub fn is_dark_mode(cx: &App) -> bool {
    cx.theme().mode.is_dark()
}

/// Unified native desktop design-system palette (Linear / Zed / macOS craftsmanship).
///
/// Surface hierarchy:
/// - Light: pure `#FFFFFF` primary canvas (`app_bg`), cool-neutral `#F6F7F9` chrome
///   (`sidebar_bg` / `panel_bg`), `#FFFFFF` cards & popovers (`card_bg` / `elevated_bg`),
///   `#F4F6F9` subtle user message tint (`user_card_bg`), crisp `#E4E7EC` hairlines.
/// - Dark: deep `#0D0F12` chrome (`sidebar_bg` / `panel_bg`), `#111318` primary canvas
///   (`app_bg`), `#171A21` cards (`card_bg`), `#181C24` floating overlays (`elevated_bg`),
///   `#1E222B` active states (`active_tab_bg`), crisp subtle hairlines.
#[derive(Clone, Copy, Debug)]
pub struct PiPalette {
    pub is_dark: bool,
    /// Primary reading/chat canvas (`#FFFFFF` light / `#111318` dark).
    pub app_bg: Hsla,
    /// Navigation chrome: titlebar, sidebar, inspector (`#F6F7F9` light / `#0D0F12` dark).
    pub sidebar_bg: Hsla,
    /// Secondary panels & settings sidebar (`#F6F7F9` light / `#0D0F12` dark).
    pub panel_bg: Hsla,
    /// Standard cards, tool blocks, grouped settings (`#FFFFFF` light / `#171A21` dark).
    pub card_bg: Hsla,
    /// Grounded composer surface (`#FFFFFF` light / `#161920` dark).
    pub composer_bg: Hsla,
    /// User message bubble surface (`#F4F6F9` light / `#1A1E27` dark).
    pub user_card_bg: Hsla,
    /// Code blocks & preformatted output (`#F6F8FA` light / `#0C0E12` dark).
    pub code_bg: Hsla,
    /// Subtle nested/secondary surface (`#F1F3F6` light / `#1B1F28` dark).
    pub surface_subtle: Hsla,
    /// Floating modals, popovers, command palette, toasts (`#FFFFFF` light / `#181C24` dark).
    pub elevated_bg: Hsla,
    /// Text inputs & search fields (`#FFFFFF` light / `#14171D` dark).
    pub input_bg: Hsla,
    /// Badges, chips, keycaps, and subtle pills (`#EFF1F5` light / `#1F242F` dark).
    pub pill_bg: Hsla,
    /// Modal backdrop scrim.
    pub scrim_bg: Hsla,
    /// Subtle hover fill for list rows & ghost controls.
    pub hover_bg: Hsla,
    /// Active tab / selected chrome pill fill.
    pub active_tab_bg: Hsla,
    /// Soft accent-tinted selection background.
    pub selected_bg: Hsla,
    /// Standard 1px structural hairline.
    pub border: Hsla,
    /// Ultra-light internal divider.
    pub border_subtle: Hsla,
    /// Stronger resting border for inputs & secondary buttons.
    pub border_strong: Hsla,
    /// Focused input / composer border highlight.
    pub focus_border: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_soft: Hsla,
    /// High-contrast foreground text/icon on filled `accent` surfaces.
    pub accent_fg: Hsla,
    pub streaming_green: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub diff_add_bg: Hsla,
    pub diff_add_fg: Hsla,
    pub diff_del_bg: Hsla,
    pub diff_del_fg: Hsla,
    pub diff_hunk_fg: Hsla,
    pub diff_gutter_fg: Hsla,
}

impl PiPalette {
    pub fn from_app(cx: &App) -> Self {
        Self::from_mode(cx.theme().mode.is_dark())
    }

    pub fn from_mode(is_dark: bool) -> Self {
        if is_dark {
            let sidebar_bg: Hsla = rgb(0x0d0f12).into();
            Self {
                is_dark: true,
                app_bg: rgb(0x111318).into(),
                sidebar_bg,
                panel_bg: sidebar_bg,
                card_bg: rgb(0x171a21).into(),
                composer_bg: rgb(0x161920).into(),
                user_card_bg: rgb(0x1a1e27).into(),
                code_bg: rgb(0x0c0e12).into(),
                surface_subtle: rgb(0x1b1f28).into(),
                elevated_bg: rgb(0x181c24).into(),
                input_bg: rgb(0x14171d).into(),
                pill_bg: rgb(0x1f242f).into(),
                scrim_bg: hsla(220.0 / 360.0, 0.30, 0.04, 0.62),
                hover_bg: hsla(220.0 / 360.0, 0.25, 0.92, 0.06),
                active_tab_bg: rgb(0x1e222b).into(),
                selected_bg: hsla(217.0 / 360.0, 0.91, 0.64, 0.14),
                border: hsla(220.0 / 360.0, 0.22, 0.85, 0.11),
                border_subtle: hsla(220.0 / 360.0, 0.22, 0.85, 0.065),
                border_strong: hsla(220.0 / 360.0, 0.22, 0.85, 0.18),
                focus_border: hsla(217.0 / 360.0, 0.91, 0.64, 0.55),
                text_primary: rgb(0xeceef2).into(),
                text_secondary: rgb(0xa6aebc).into(),
                text_muted: rgb(0x6e7787).into(),
                accent: rgb(0x3b82f6).into(),
                accent_hover: rgb(0x60a5fa).into(),
                accent_soft: hsla(217.0 / 360.0, 0.91, 0.60, 0.15),
                accent_fg: rgb(0xffffff).into(),
                streaming_green: rgb(0x34d399).into(),
                success: rgb(0x34d399).into(),
                warning: rgb(0xfbbf24).into(),
                danger: rgb(0xf87171).into(),
                diff_add_bg: hsla(152.0 / 360.0, 0.55, 0.42, 0.14),
                diff_add_fg: rgb(0x4ade80).into(),
                diff_del_bg: hsla(0.0, 0.72, 0.55, 0.14),
                diff_del_fg: rgb(0xf87171).into(),
                diff_hunk_fg: rgb(0x60a5fa).into(),
                diff_gutter_fg: rgb(0x525b6b).into(),
            }
        } else {
            let sidebar_bg: Hsla = rgb(0xf6f7f9).into();
            Self {
                is_dark: false,
                app_bg: rgb(0xffffff).into(),
                sidebar_bg,
                panel_bg: sidebar_bg,
                card_bg: rgb(0xffffff).into(),
                composer_bg: rgb(0xffffff).into(),
                user_card_bg: rgb(0xf4f6f9).into(),
                code_bg: rgb(0xf6f8fa).into(),
                surface_subtle: rgb(0xf1f3f6).into(),
                elevated_bg: rgb(0xffffff).into(),
                input_bg: rgb(0xffffff).into(),
                pill_bg: rgb(0xeff1f5).into(),
                scrim_bg: hsla(222.0 / 360.0, 0.25, 0.08, 0.28),
                hover_bg: hsla(220.0 / 360.0, 0.14, 0.12, 0.045),
                active_tab_bg: rgb(0xffffff).into(),
                selected_bg: hsla(221.0 / 360.0, 0.83, 0.53, 0.08),
                border: rgb(0xe4e7ec).into(),
                border_subtle: rgb(0xeef0f4).into(),
                border_strong: rgb(0xd0d5dd).into(),
                focus_border: hsla(221.0 / 360.0, 0.83, 0.53, 0.45),
                text_primary: rgb(0x111318).into(),
                text_secondary: rgb(0x4b5563).into(),
                text_muted: rgb(0x7b8494).into(),
                accent: rgb(0x2563eb).into(),
                accent_hover: rgb(0x1d4ed8).into(),
                accent_soft: hsla(221.0 / 360.0, 0.83, 0.53, 0.10),
                accent_fg: rgb(0xffffff).into(),
                streaming_green: rgb(0x059669).into(),
                success: rgb(0x059669).into(),
                warning: rgb(0xd97706).into(),
                danger: rgb(0xdc2626).into(),
                diff_add_bg: hsla(142.0 / 360.0, 0.65, 0.45, 0.10),
                diff_add_fg: rgb(0x047857).into(),
                diff_del_bg: hsla(352.0 / 360.0, 0.78, 0.52, 0.09),
                diff_del_fg: rgb(0xbe123c).into(),
                diff_hunk_fg: rgb(0x2563eb).into(),
                diff_gutter_fg: rgb(0x94a3b8).into(),
            }
        }
    }
}

pub fn radius_sm() -> Pixels {
    px(6.0)
}

pub fn radius_md() -> Pixels {
    px(8.0)
}

pub fn radius_lg() -> Pixels {
    px(12.0)
}

pub fn radius_xl() -> Pixels {
    px(14.0)
}

pub fn radius_pill() -> Pixels {
    px(999.0)
}
