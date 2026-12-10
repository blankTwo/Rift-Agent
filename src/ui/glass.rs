//! Refined native desktop controls for GPUI (buttons, segmented control, switch, search field).
//!
//! Preserves spring-driven tactile feedback (1px press sink, sliding segmented thumb,
//! smooth switch knob travel) with crisp native surfaces, 1px hairlines, and high-clarity
//! Light & Dark contrast.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{spring, Spring};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::theme::{radius_md, radius_sm, PiPalette};

/// Minimum space between adjacent controls, in px.
pub const GLASS_GAP: f32 = 8.0;

pub const GLASS_H_SM: f32 = 32.0;
pub const GLASS_H_MD: f32 = 40.0;
pub const GLASS_H_LG: f32 = 48.0;

/// Press spring parameters for the subtle 1px tactile sink.
pub const PRESS_OMEGA: f32 = 16.0;
pub const PRESS_ZETA: f32 = 0.6;
/// Switch knob travel spring.
const FLIP_OMEGA: f32 = 15.0;
const FLIP_ZETA: f32 = 0.7;
/// Segmented thumb slide spring.
const SLIDE_OMEGA: f32 = 14.0;
const SLIDE_ZETA: f32 = 0.75;

// Compact settings switch beside 12px text.
const SWITCH_W: f32 = 40.0;
const SWITCH_H: f32 = 24.0;
const KNOB: f32 = 20.0;
const SWITCH_PAD: f32 = 2.0;

/// Response period, in seconds, for a natural frequency `ω` in rad/s.
pub fn spring_response_secs(omega: f32) -> f32 {
    std::f32::consts::TAU / omega
}

fn spring_for(omega: f32, zeta: f32) -> Spring {
    Spring::new(Duration::from_secs_f32(spring_response_secs(omega))).with_damping(zeta)
}

/// Analytic damped spring step from the reference solver.
/// `ω` is the natural frequency and `ζ` is the damping ratio (`1` = critical).
#[cfg_attr(not(test), allow(dead_code))]
pub fn step_spring(
    position: &mut f32,
    velocity: &mut f32,
    target: f32,
    omega: f32,
    zeta: f32,
    dt: f32,
) {
    let d = *position - target;
    if zeta > 0.9995 {
        let b = *velocity + omega * d;
        let e = (-omega * dt).exp();
        *position = target + (d + b * dt) * e;
        *velocity = (*velocity - omega * b * dt) * e;
    } else {
        let wd = omega * (1.0 - zeta * zeta).sqrt();
        let b = (*velocity + zeta * omega * d) / wd;
        let e = (-zeta * omega * dt).exp();
        let (sin, cos) = (wd * dt).sin_cos();
        let x = (d * cos + b * sin) * e;
        *position = target + x;
        *velocity = e * wd * (b * cos - d * sin) - zeta * omega * x;
    }
    let settled =
        (*position - target).abs() < 5e-4 * target.abs().max(1.0) && velocity.abs() < 0.005;
    if settled {
        *position = target;
        *velocity = 0.0;
    }
}

/// Half-extents of a slider thumb as it grows from a resting pill into a lens.
#[allow(dead_code)]
pub fn pressed_lens_halves(press: f32, rest: (f32, f32), lens: (f32, f32)) -> (f32, f32) {
    let p = press.clamp(-0.12, 1.15);
    (
        rest.0 / 2.0 + (lens.0 / 2.0 - rest.0 / 2.0) * p,
        rest.1 / 2.0 + (lens.1 / 2.0 - rest.1 / 2.0) * p,
    )
}

fn child_id(id: &ElementId, name: &str) -> ElementId {
    ElementId::NamedChild(Arc::new(id.clone()), SharedString::from(name))
}

/// Secondary button fill: clean crisp surface in both Light and Dark modes.
fn button_fill(palette: &PiPalette, hovered: bool) -> Hsla {
    if palette.is_dark {
        if hovered {
            rgb(0x252a36).into()
        } else {
            palette.surface_subtle
        }
    } else if hovered {
        palette.surface_subtle
    } else {
        palette.card_bg
    }
}

/// Resting 1px border for secondary buttons.
fn button_border(palette: &PiPalette) -> Hsla {
    palette.border_strong
}

fn track_well(palette: &PiPalette) -> Hsla {
    if palette.is_dark {
        rgb(0x13161c).into()
    } else {
        palette.pill_bg
    }
}

/// Switch track: accent when enabled, calm neutral when disabled.
fn switch_track(palette: &PiPalette, enabled: bool) -> Hsla {
    if enabled {
        palette.accent
    } else if palette.is_dark {
        rgb(0x2d3340).into()
    } else {
        rgb(0xd8dce3).into()
    }
}

fn switch_knob() -> Hsla {
    hsla(0.0, 0.0, 1.0, 1.0)
}

#[derive(Clone, Copy)]
enum GlassHeight {
    Sm,
    Md,
    Lg,
}

impl GlassHeight {
    fn px(self) -> f32 {
        match self {
            Self::Sm => GLASS_H_SM,
            Self::Md => GLASS_H_MD,
            Self::Lg => GLASS_H_LG,
        }
    }
}

/// Crisp native desktop button. Callers chain `.small()`, `.label()`, `.icon()`, `.on_click()`.
#[derive(IntoElement)]
pub struct GlassButton {
    id: ElementId,
    palette: PiPalette,
    label: SharedString,
    icon: Option<IconName>,
    height: GlassHeight,
    emphasis: bool,
    full_width: bool,
    on_click: Option<ClickHandler>,
}

/// The one callback shape every glass control takes; clippy counts the inline
/// spelling as an unreadable type.
pub type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub fn glass_button(id: impl Into<ElementId>, palette: &PiPalette, _cx: &App) -> GlassButton {
    GlassButton {
        id: id.into(),
        palette: *palette,
        label: SharedString::default(),
        icon: None,
        height: GlassHeight::Sm,
        emphasis: false,
        full_width: false,
        on_click: None,
    }
}

/// Primary accent CTA button (e.g. 发送 / 保存 / 完成 / 新建会话).
pub fn glass_emphasis(id: impl Into<ElementId>, palette: &PiPalette, cx: &App) -> GlassButton {
    let mut button = glass_button(id, palette, cx);
    button.emphasis = true;
    button
}

impl GlassButton {
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    pub fn icon(mut self, icon: impl Into<IconName>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// 32px. Compact button used in toolbars and modal actions.
    pub fn xsmall(mut self) -> Self {
        self.height = GlassHeight::Sm;
        self
    }

    /// 32px.
    pub fn small(mut self) -> Self {
        self.height = GlassHeight::Sm;
        self
    }

    /// 40px.
    #[allow(dead_code)]
    pub fn medium(mut self) -> Self {
        self.height = GlassHeight::Md;
        self
    }

    /// 48px.
    #[allow(dead_code)]
    pub fn large(mut self) -> Self {
        self.height = GlassHeight::Lg;
        self
    }

    pub fn w_full(mut self) -> Self {
        self.full_width = true;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for GlassButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let enabled = self.on_click.is_some();
        let pressed_state = window.use_keyed_state(child_id(&id, "pressed"), cx, |_, _| false);
        let pressed = enabled && *pressed_state.read(cx);

        let press = spring(
            (id.clone(), "spring-press"),
            if pressed { 1.0 } else { 0.0 },
            spring_for(PRESS_OMEGA, PRESS_ZETA),
            window,
            cx,
        );

        let base = self.height.px();
        let sink = press * 1.0;
        let icon_only = self.label.is_empty() && self.icon.is_some();
        let pad_x = if icon_only { 0.0 } else { 12.0 };
        let (fill, fill_hover, border, text) = if self.emphasis {
            (
                self.palette.accent,
                self.palette.accent_hover,
                self.palette.accent,
                self.palette.accent_fg,
            )
        } else {
            (
                button_fill(&self.palette, false),
                button_fill(&self.palette, true),
                button_border(&self.palette),
                self.palette.text_primary,
            )
        };
        let on_click = self.on_click.clone();

        div()
            .id(id)
            .when(self.full_width, |this| this.w_full().flex_1())
            .when(icon_only && !self.full_width, |this| this.w(px(base)))
            .flex_shrink_0()
            .h(px(base))
            .mt(px(sink))
            .px(px(pad_x))
            .rounded(radius_md())
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .bg(fill)
            .border_1()
            .border_color(border)
            .shadow_xs()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(text)
            .opacity(if enabled { 1.0 } else { 0.45 })
            .when(enabled, |this| {
                this.cursor_pointer().hover(|style| style.bg(fill_hover))
            })
            .on_mouse_down(MouseButton::Left, {
                let pressed_state = pressed_state.clone();
                move |_, _, cx| {
                    if !enabled {
                        return;
                    }
                    pressed_state.update(cx, |value, cx| {
                        *value = true;
                        cx.notify();
                    });
                }
            })
            .on_mouse_up(MouseButton::Left, {
                let pressed_state = pressed_state.clone();
                move |_, _, cx| {
                    pressed_state.update(cx, |value, cx| {
                        if *value {
                            *value = false;
                            cx.notify();
                        }
                    });
                }
            })
            .on_mouse_up_out(MouseButton::Left, {
                let pressed_state = pressed_state.clone();
                move |_, _, cx| {
                    pressed_state.update(cx, |value, cx| {
                        if *value {
                            *value = false;
                            cx.notify();
                        }
                    });
                }
            })
            .when_some(on_click, |this, handler| {
                this.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .when_some(self.icon, |this, icon| {
                this.child(Icon::new(icon).xsmall().text_color(text))
            })
            .when(!self.label.is_empty(), |this| this.child(self.label))
    }
}

pub struct GlassSegment {
    id: ElementId,
    label: SharedString,
    on_click: ClickHandler,
}

impl GlassSegment {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on_click: Rc::new(on_click),
        }
    }
}

/// Native segmented control with a spring-animated sliding thumb.
#[derive(IntoElement)]
pub struct GlassSegmented {
    id: ElementId,
    palette: PiPalette,
    active: usize,
    segments: Vec<GlassSegment>,
}

pub fn glass_segmented(
    id: impl Into<ElementId>,
    active: usize,
    palette: &PiPalette,
    segments: Vec<GlassSegment>,
) -> GlassSegmented {
    GlassSegmented {
        id: id.into(),
        palette: *palette,
        active,
        segments,
    }
}

impl RenderOnce for GlassSegmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let count = self.segments.len().max(1);
        let active = self.active.min(count - 1);
        let id = self.id.clone();
        let n = count as f32;
        let pos = spring(
            (id.clone(), "spring-slide"),
            active as f32,
            spring_for(SLIDE_OMEGA, SLIDE_ZETA),
            window,
            cx,
        );
        let frac = (pos / n).clamp(-0.02, (1.0 - 1.0 / n) + 0.02);
        let palette = self.palette;
        let thumb = if palette.is_dark {
            rgb(0x232834).into()
        } else {
            palette.card_bg
        };

        div()
            .id(id)
            .flex_shrink_0()
            .h(px(GLASS_H_SM))
            .p(px(2.0))
            .rounded(radius_md())
            .bg(track_well(&palette))
            .border_1()
            .border_color(palette.border_subtle)
            .child(
                div()
                    .relative()
                    .flex()
                    .size_full()
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .h_full()
                            .left(relative(frac))
                            .w(relative(1.0 / n))
                            .rounded(radius_sm())
                            .bg(thumb)
                            .border_1()
                            .border_color(palette.border_subtle)
                            .shadow_xs(),
                    )
                    .child(div().flex().size_full().children(
                        self.segments.into_iter().enumerate().map(|(idx, segment)| {
                            let selected = idx == active;
                            let handler = segment.on_click.clone();
                            div()
                                .id(segment.id)
                                .flex_1()
                                .h_full()
                                .min_w(px(56.0))
                                .px(px(10.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(radius_sm())
                                .cursor_pointer()
                                .text_xs()
                                .font_weight(if selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::MEDIUM
                                })
                                .text_color(if selected {
                                    palette.text_primary
                                } else {
                                    palette.text_secondary
                                })
                                .on_click(move |event, window, cx| handler(event, window, cx))
                                .child(segment.label)
                        }),
                    )),
            )
    }
}

/// Compact 40×24 settings toggle switch with spring knob travel.
#[derive(IntoElement)]
pub struct GlassSwitch {
    id: ElementId,
    enabled: bool,
    palette: PiPalette,
    on_click: ClickHandler,
}

pub fn glass_switch(
    id: impl Into<ElementId>,
    enabled: bool,
    palette: &PiPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> GlassSwitch {
    GlassSwitch {
        id: id.into(),
        enabled,
        palette: *palette,
        on_click: Rc::new(on_click),
    }
}

impl RenderOnce for GlassSwitch {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let travel = (SWITCH_W - KNOB - SWITCH_PAD * 2.0).max(0.0);
        let flip = spring(
            (id.clone(), "spring-flip"),
            if self.enabled { 1.0 } else { 0.0 },
            spring_for(FLIP_OMEGA, FLIP_ZETA),
            window,
            cx,
        );
        let x = (flip * travel).clamp(-1.5, travel + 1.5);
        let track = switch_track(&self.palette, self.enabled);
        let handler = self.on_click.clone();

        div()
            .id(id)
            .w(px(SWITCH_W))
            .h(px(SWITCH_H))
            .flex_shrink_0()
            .rounded_full()
            .bg(track)
            .cursor_pointer()
            .on_click(move |event, window, cx| handler(event, window, cx))
            .child(
                div()
                    .mt(px(SWITCH_PAD))
                    .ml(px(SWITCH_PAD + x))
                    .w(px(KNOB))
                    .h(px(KNOB))
                    .rounded_full()
                    .bg(switch_knob())
                    .border_1()
                    .border_color(hsla(0.0, 0.0, 0.0, 0.08)),
            )
    }
}

/// Clean native search input container with integrated clear button.
#[derive(IntoElement)]
pub struct GlassSearch {
    id: ElementId,
    palette: PiPalette,
    has_text: bool,
    height: f32,
    full_width: bool,
    width: Option<f32>,
    field: AnyElement,
    on_clear: ClickHandler,
    on_activate: Option<ClickHandler>,
}

pub fn glass_search_field(
    id: impl Into<ElementId>,
    palette: &PiPalette,
    has_text: bool,
    field: impl IntoElement,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> GlassSearch {
    GlassSearch {
        id: id.into(),
        palette: *palette,
        has_text,
        height: GLASS_H_SM,
        full_width: false,
        width: None,
        field: field.into_any_element(),
        on_clear: Rc::new(on_clear),
        on_activate: None,
    }
}

impl GlassSearch {
    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn w_full(mut self) -> Self {
        self.full_width = true;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// The whole field is the click target (e.g. titlebar opens the command palette).
    pub fn on_activate(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_activate = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for GlassSearch {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let drop = (self.height - 12.0).clamp(18.0, 24.0);
        let show_clear = self.has_text;
        let on_clear = self.on_clear.clone();
        let on_activate = self.on_activate.clone();
        let muted = self.palette.text_muted;
        let reserve = if show_clear { drop + 4.0 } else { 0.0 };
        let border_hover = self.palette.border_strong;

        div()
            .id(id.clone())
            .relative()
            .when(self.full_width, |this| this.w_full())
            .when_some(self.width, |this, width| this.w(px(width)))
            .h(px(self.height))
            .flex_shrink_0()
            .rounded(radius_md())
            .bg(self.palette.input_bg)
            .border_1()
            .border_color(self.palette.border)
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(px(7.0))
            .pl(px(10.0))
            .pr(px(8.0 + reserve))
            .text_xs()
            .text_color(muted)
            .when(on_activate.is_some(), |this| {
                this.cursor_pointer()
                    .hover(move |s| s.border_color(border_hover))
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .when_some(on_activate, |this, handler| {
                this.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .child(Icon::new(IconName::Search).size(px(13.0)).text_color(muted))
            .child(div().flex_1().min_w_0().child(self.field))
            .when(show_clear, |this| {
                let clear_id = child_id(&id, "clear");
                this.child(
                    div()
                        .id(clear_id)
                        .absolute()
                        .right(px(5.0))
                        .top(px(((self.height - drop) / 2.0 - 1.0).max(0.0)))
                        .w(px(drop))
                        .h(px(drop))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(track_well(&self.palette))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(move |event, window, cx| {
                            cx.stop_propagation();
                            on_clear(event, window, cx);
                        })
                        .child(Icon::new(IconName::Close).size(px(11.0)).text_color(muted)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{hsla, rgb};

    use super::{
        button_border, button_fill, pressed_lens_halves, step_spring, switch_knob, switch_track,
        PiPalette, GLASS_GAP, GLASS_H_LG, GLASS_H_MD, GLASS_H_SM, KNOB, PRESS_OMEGA, PRESS_ZETA,
        SWITCH_H, SWITCH_PAD, SWITCH_W,
    };

    fn settle(target: f32, omega: f32, zeta: f32) -> (f32, f32) {
        let mut x = 0.0;
        let mut v = 0.0;
        let dt = 1.0 / 120.0;
        for _ in 0..360 {
            step_spring(&mut x, &mut v, target, omega, zeta, dt);
        }
        (x, v)
    }

    #[test]
    fn press_spring_settles_on_the_target() {
        let (x, v) = settle(1.0, PRESS_OMEGA, PRESS_ZETA);
        assert!((x - 1.0).abs() < 1e-3, "position {x}");
        assert!(v.abs() < 1e-3, "velocity {v}");
    }

    #[test]
    fn secondary_button_uses_clean_native_surfaces() {
        let light = PiPalette::from_mode(false);
        let fill = button_fill(&light, false);
        let hover = button_fill(&light, true);
        assert_eq!(fill, light.card_bg);
        assert_eq!(hover, light.surface_subtle);
        assert_eq!(button_border(&light), light.border_strong);

        let dark = PiPalette::from_mode(true);
        let dark_fill = button_fill(&dark, false);
        let dark_hover = button_fill(&dark, true);
        assert_eq!(dark_fill, dark.surface_subtle);
        assert_ne!(dark_hover, dark_fill);
        assert_eq!(button_border(&dark), dark.border_strong);
    }

    #[test]
    fn control_sizes_and_gap_match_the_spec() {
        assert_eq!([GLASS_H_SM, GLASS_H_MD, GLASS_H_LG], [32.0, 40.0, 48.0]);
        const { assert!(GLASS_GAP >= 8.0) };
    }

    #[test]
    fn switch_is_a_small_settings_control() {
        assert_eq!(
            [SWITCH_W, SWITCH_H, KNOB, SWITCH_PAD],
            [40.0, 24.0, 20.0, 2.0]
        );
        const { assert!(SWITCH_H < GLASS_H_SM) };
        assert!(((SWITCH_H - KNOB) / 2.0 - SWITCH_PAD).abs() < 1e-4);
        const { assert!(SWITCH_W - KNOB - SWITCH_PAD * 2.0 > 0.0) };

        let light = PiPalette::from_mode(false);
        assert_eq!(switch_track(&light, true), light.accent);
        assert_eq!(switch_track(&light, false), rgb(0xd8dce3).into());
        assert_eq!(switch_knob(), hsla(0.0, 0.0, 1.0, 1.0));

        let dark = PiPalette::from_mode(true);
        assert_eq!(switch_track(&dark, true), dark.accent);
        assert_eq!(switch_track(&dark, false), rgb(0x2d3340).into());
    }

    #[test]
    fn lens_grows_from_the_resting_pill() {
        let rest = (132.0, 68.0);
        let lens = (245.0, 120.0);
        let (hx, hy) = pressed_lens_halves(0.0, rest, lens);
        assert!((hx - rest.0 / 2.0).abs() < 1e-4);
        assert!((hy - rest.1 / 2.0).abs() < 1e-4);
        let (hx, hy) = pressed_lens_halves(1.0, rest, lens);
        assert!((hx - lens.0 / 2.0).abs() < 1e-4);
        assert!((hy - lens.1 / 2.0).abs() < 1e-4);
        let (mid_x, _) = pressed_lens_halves(0.5, rest, lens);
        assert!(mid_x > rest.0 / 2.0 && mid_x < lens.0 / 2.0);
    }
}
