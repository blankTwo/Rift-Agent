use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::{hsla, px, rgb, App, Hsla, ParentElement, Pixels, Styled};

pub const TITLEBAR_HEIGHT: f32 = 42.0;
pub const SIDEBAR_WIDTH: f32 = 272.0;
pub const INSPECTOR_WIDTH: f32 = 380.0;
pub const CHAT_MAX_WIDTH: f32 = 860.0;

/// Synchronize `gpui_kit::component::Theme` to Dark or Light mode,
/// including a luminous Obsidian Prism caret inspired by `smooth-caret.js`.
pub fn apply_theme_mode(dark: bool, cx: &mut App) {
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
    let palette = PiPalette::from_mode(dark);
    Theme::global_mut(cx).caret = if dark {
        palette.prism_cyan
    } else {
        palette.prism_cobalt
    };
}

/// Returns `true` when the active GPUI Kit theme is Dark mode.
pub fn is_dark_mode(cx: &App) -> bool {
    cx.theme().mode.is_dark()
}

/// Obsidian Prism Dark-first semantic color palette with a crisp Light counterpart.
#[derive(Clone, Copy, Debug)]
pub struct PiPalette {
    pub is_dark: bool,
    pub app_bg: Hsla,
    pub sidebar_bg: Hsla,
    pub panel_bg: Hsla,
    pub card_bg: Hsla,
    pub composer_bg: Hsla,
    pub user_card_bg: Hsla,
    pub code_bg: Hsla,
    pub hover_bg: Hsla,
    pub active_tab_bg: Hsla,
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_soft: Hsla,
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
    // Obsidian Prism elevated & iridescent rim tokens
    pub prism_surface: Hsla,
    pub pill_bg: Hsla,
    pub glass_highlight: Hsla,
    pub focus_border: Hsla,
    pub prism_cobalt: Hsla,
    pub prism_cyan: Hsla,
    pub prism_iris: Hsla,
    pub prism_coral: Hsla,
    pub prism_amber: Hsla,
    pub prism_indigo: Hsla,
    // Apple Liquid Glass translucent surface & specular rim tokens
    pub lg_surface: Hsla,
    pub lg_surface_elevated: Hsla,
    pub lg_pill: Hsla,
    pub lg_specular_top: Hsla,
    pub lg_specular_bottom: Hsla,
}

impl PiPalette {
    pub fn from_app(cx: &App) -> Self {
        Self::from_mode(cx.theme().mode.is_dark())
    }

    pub fn from_mode(is_dark: bool) -> Self {

        if is_dark {
            Self {
                is_dark: true,
                app_bg: rgb(0x0b0b0e).into(),
                sidebar_bg: rgb(0x09090b).into(),
                panel_bg: rgb(0x131419).into(),
                card_bg: rgb(0x14151b).into(),
                composer_bg: rgb(0x14151c).into(),
                user_card_bg: rgb(0x171923).into(),
                code_bg: rgb(0x090a0d).into(),
                hover_bg: hsla(224.0 / 360.0, 0.30, 0.90, 0.065),
                active_tab_bg: rgb(0x1c1e26).into(),
                border: hsla(224.0 / 360.0, 0.85, 0.90, 0.11),
                border_subtle: hsla(224.0 / 360.0, 0.85, 0.90, 0.065),
                text_primary: rgb(0xf2f2f5).into(),
                text_secondary: rgb(0xc4c4ce).into(),
                text_muted: rgb(0x8a8a98).into(),
                accent: rgb(0x669df6).into(),
                accent_hover: rgb(0x8ab4f8).into(),
                accent_soft: hsla(217.0 / 360.0, 0.89, 0.68, 0.14),
                streaming_green: rgb(0x34d399).into(),
                success: rgb(0x50a37b).into(),
                warning: rgb(0xf2b84b).into(),
                danger: rgb(0xe5534b).into(),
                diff_add_bg: hsla(136.0 / 360.0, 0.53, 0.43, 0.14),
                diff_add_fg: rgb(0x4cc39a).into(),
                diff_del_bg: hsla(5.0 / 360.0, 0.81, 0.56, 0.14),
                diff_del_fg: rgb(0xf87171).into(),
                diff_hunk_fg: rgb(0x8ab4f8).into(),
                diff_gutter_fg: rgb(0x596070).into(),
                prism_surface: rgb(0x171820).into(),
                pill_bg: rgb(0x1c1d24).into(),
                glass_highlight: hsla(0.0, 0.0, 1.0, 0.09),
                focus_border: hsla(217.0 / 360.0, 0.89, 0.68, 0.52),
                prism_cobalt: rgb(0x4285f4).into(),
                prism_cyan: rgb(0x5cc6fc).into(),
                prism_iris: rgb(0x9b72cb).into(),
                prism_coral: rgb(0xea4335).into(),
                prism_amber: rgb(0xfbbc04).into(),
                prism_indigo: rgb(0x5b6af5).into(),
                lg_surface: hsla(228.0 / 360.0, 0.24, 0.11, 0.78),
                lg_surface_elevated: hsla(228.0 / 360.0, 0.22, 0.15, 0.88),
                lg_pill: hsla(224.0 / 360.0, 0.28, 0.92, 0.08),
                lg_specular_top: hsla(214.0 / 360.0, 0.72, 0.97, 0.25),
                lg_specular_bottom: hsla(224.0 / 360.0, 0.50, 0.80, 0.05),
            }
        } else {
            Self {
                is_dark: false,
                app_bg: rgb(0xf4f7fb).into(),
                sidebar_bg: rgb(0xe8eef6).into(),
                panel_bg: rgb(0xedf3fb).into(),
                card_bg: rgb(0xffffff).into(),
                composer_bg: rgb(0xffffff).into(),
                user_card_bg: rgb(0xeaf1fb).into(),
                code_bg: rgb(0xeef3fa).into(),
                hover_bg: hsla(222.0 / 360.0, 0.47, 0.11, 0.06),
                active_tab_bg: rgb(0xffffff).into(),
                border: hsla(222.0 / 360.0, 0.47, 0.11, 0.14),
                border_subtle: hsla(222.0 / 360.0, 0.47, 0.11, 0.085),
                text_primary: rgb(0x0f172a).into(),
                text_secondary: rgb(0x334155).into(),
                text_muted: rgb(0x596880).into(),
                accent: rgb(0x2563eb).into(),
                accent_hover: rgb(0x1d4ed8).into(),
                accent_soft: hsla(221.0 / 360.0, 0.83, 0.53, 0.10),
                streaming_green: rgb(0x059669).into(),
                success: rgb(0x059669).into(),
                warning: rgb(0xd97706).into(),
                danger: rgb(0xdc2626).into(),
                diff_add_bg: hsla(136.0 / 360.0, 0.53, 0.43, 0.11),
                diff_add_fg: rgb(0x047857).into(),
                diff_del_bg: hsla(5.0 / 360.0, 0.81, 0.56, 0.10),
                diff_del_fg: rgb(0xbe123c).into(),
                diff_hunk_fg: rgb(0x2563eb).into(),
                diff_gutter_fg: rgb(0x94a3b8).into(),
                prism_surface: rgb(0xffffff).into(),
                pill_bg: rgb(0xeef3fa).into(),
                glass_highlight: hsla(0.0, 0.0, 1.0, 0.88),
                focus_border: hsla(221.0 / 360.0, 0.83, 0.53, 0.48),
                prism_cobalt: rgb(0x2563eb).into(),
                prism_cyan: rgb(0x0284c7).into(),
                prism_iris: rgb(0x7c3aed).into(),
                prism_coral: rgb(0xea4335).into(),
                prism_amber: rgb(0xd97706).into(),
                prism_indigo: rgb(0x4f46e5).into(),
                lg_surface: hsla(216.0 / 360.0, 0.45, 0.99, 0.80),
                lg_surface_elevated: hsla(0.0, 0.0, 1.0, 0.92),
                lg_pill: hsla(218.0 / 360.0, 0.36, 0.98, 0.72),
                lg_specular_top: hsla(0.0, 0.0, 1.0, 0.95),
                lg_specular_bottom: hsla(220.0 / 360.0, 0.35, 0.45, 0.16),
            }
        }
    }
}

fn lerp_hsla(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let t = t.clamp(0.0, 1.0);
    let mut dh = b.h - a.h;
    if dh > 0.5 {
        dh -= 1.0;
    } else if dh < -0.5 {
        dh += 1.0;
    }
    let h = (a.h + dh * t).rem_euclid(1.0);
    let s = a.s + (b.s - a.s) * t;
    let l = a.l + (b.l - a.l) * t;
    let alpha = a.a + (b.a - a.a) * t;
    hsla(h, s, l, alpha)
}

fn sample_prism_ring(palette: &PiPalette, pos: f32) -> Hsla {
    let stops = [
        palette.prism_cobalt,
        palette.prism_cyan,
        palette.prism_iris,
        palette.prism_coral,
        palette.prism_amber,
    ];
    let scaled = pos.rem_euclid(1.0) * stops.len() as f32;
    let idx = (scaled.floor() as usize) % stops.len();
    let next = (idx + 1) % stops.len();
    let frac = scaled - scaled.floor();
    lerp_hsla(stops[idx], stops[next], frac)
}

/// 135deg Apple Liquid Glass specular border fill: bright top-left highlight fading toward bottom-right.
pub fn lg_specular_border_bg(palette: &PiPalette) -> gpui_kit::Background {
    gpui_kit::linear_gradient(
        135.0,
        gpui_kit::linear_color_stop(palette.lg_specular_top, 0.0),
        gpui_kit::linear_color_stop(palette.lg_specular_bottom, 1.0),
    )
}

/// Animated 4-sided Obsidian Prism flowing gradient border.
/// Continuously rotates the gradient angle (`phase * 360.0`) and interpolates both stops
/// around the 5 Obsidian Prism hues (`cobalt -> cyan -> iris -> coral -> amber -> cobalt`).
pub fn flowing_prism_border_bg(
    palette: &PiPalette,
    phase: f32,
    vibrant: bool,
) -> gpui_kit::Background {
    let p = phase.rem_euclid(1.0);
    let angle = p * 360.0;
    let alpha = if vibrant {
        if palette.is_dark { 0.94 } else { 0.82 }
    } else if palette.is_dark {
        0.62
    } else {
        0.48
    };
    let mut start = sample_prism_ring(palette, p);
    start.a = alpha;
    let mut end = sample_prism_ring(palette, p + 0.42);
    end.a = alpha;
    gpui_kit::linear_gradient(
        angle,
        gpui_kit::linear_color_stop(start, 0.0),
        gpui_kit::linear_color_stop(end, 1.0),
    )
}

/// Subtle 2px Obsidian Prism iridescent top-rim accent bar for elevated cards and composer.
/// 4-sided Obsidian Prism iridescent gradient fill used as a 1.5px outer border frame.
pub fn prism_border_bg(palette: &PiPalette, vibrant: bool) -> gpui_kit::Background {
    let alpha = if vibrant {
        if palette.is_dark { 0.92 } else { 0.80 }
    } else if palette.is_dark {
        0.58
    } else {
        0.46
    };
    let mut start = palette.prism_cyan;
    start.a = alpha;
    let mut end = palette.prism_iris;
    end.a = alpha;
    gpui_kit::linear_gradient(
        135.0,
        gpui_kit::linear_color_stop(start, 0.0),
        gpui_kit::linear_color_stop(end, 1.0),
    )
}

pub fn radius_lg_inner() -> Pixels {
    px(10.5)
}

#[allow(dead_code)]
pub fn render_prism_rim(palette: &PiPalette, vibrant: bool) -> gpui_kit::Div {
    let opacity = if vibrant {
        if palette.is_dark { 0.95 } else { 0.85 }
    } else if palette.is_dark {
        0.58
    } else {
        0.48
    };

    gpui_kit::div()
        .w_full()
        .h(px(2.0))
        .flex()
        .opacity(opacity)
        .child(gpui_kit::div().flex_1().h_full().bg(palette.prism_cobalt))
        .child(gpui_kit::div().flex_1().h_full().bg(palette.prism_cyan))
        .child(gpui_kit::div().flex_1().h_full().bg(palette.prism_iris))
        .child(gpui_kit::div().flex_1().h_full().bg(palette.prism_coral))
        .child(gpui_kit::div().flex_1().h_full().bg(palette.prism_amber))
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
    px(18.0)
}

pub fn radius_pill() -> Pixels {
    px(999.0)
}
