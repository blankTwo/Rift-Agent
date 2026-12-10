//! Glass controls for GPUI, following `bilalgursen/liquid-glass`.
//!
//! Buttons use the CSS fallback in `glass-button.tsx`: the look when there is
//! no WebGL engine (`engine.ts` returns null without WebGL2, and the host keeps
//! its CSS). That is a 32px pill, frosted white at 60% (`bg-white/60`), a 1px
//! `border-black/10` hairline, and `shadow-sm`. Emphasis only changes the label
//! color. The WebGL lens in `glass-layer.tsx` (growX / growY on
//! `SPRINGS.hoverX` / `hoverY`) is not drawn here, and a button does not change
//! size on hover.
//!
//! A press sinks one pixel on `SPRINGS.press` from `engine.ts`. A segmented
//! thumb slides on `SPRINGS.slide`. A switch knob travels as `controls/Switch.tsx`
//! does. Separate controls stay at least [`GLASS_GAP`] px apart.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{spring, Spring};
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::theme::{lg_specular_border_bg, PiPalette};

/// Minimum space between two glass buttons, in px. Closer than this, they read as one drop.
pub const GLASS_GAP: f32 = 8.0;

pub const GLASS_H_SM: f32 = 32.0;
pub const GLASS_H_MD: f32 = 40.0;
pub const GLASS_H_LG: f32 = 48.0;

/// `SPRINGS.press` in `engine.ts`: the host's press scale, and the one-pixel sink here.
pub const PRESS_OMEGA: f32 = 16.0;
pub const PRESS_ZETA: f32 = 0.6;
/// Knob travel in `controls/Switch.tsx`: ω = 15, ζ = 1 − knobBounce (0.3).
const FLIP_OMEGA: f32 = 15.0;
const FLIP_ZETA: f32 = 0.7;
/// `SPRINGS.slide` in `engine.ts`.
const SLIDE_OMEGA: f32 = 14.0;
const SLIDE_ZETA: f32 = 0.75;

// Settings switch beside 12px text. Not the 32px glass button (GLASS_H_SM).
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
pub fn step_spring(position: &mut f32, velocity: &mut f32, target: f32, omega: f32, zeta: f32, dt: f32) {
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
    let settled = (*position - target).abs() < 5e-4 * target.abs().max(1.0) && velocity.abs() < 0.005;
    if settled {
        *position = target;
        *velocity = 0.0;
    }
}

/// Half-extents of a slider thumb as it grows from a resting pill into a lens.
/// `press` is the press spring and may pass 0 or 1. No slider is mounted in
/// this app; the mapping is here so a real slider can use it later.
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

/// CSS fallback from `glass-button.tsx`: `bg-white/60` / `dark:bg-white/10`.
/// Hover is a static fill, not a size change. The WebGL lens is not painted.
fn button_fill(palette: &PiPalette, hovered: bool) -> Hsla {
    if palette.is_dark {
        hsla(0.0, 0.0, 1.0, if hovered { 0.16 } else { 0.10 })
    } else {
        hsla(0.0, 0.0, 1.0, if hovered { 0.78 } else { 0.60 })
    }
}

/// `border-black/10` / `dark:border-white/15`.
fn button_border(palette: &PiPalette) -> Hsla {
    if palette.is_dark {
        hsla(0.0, 0.0, 1.0, 0.15)
    } else {
        hsla(0.0, 0.0, 0.0, 0.10)
    }
}

fn face_fill(palette: &PiPalette) -> Background {
    if palette.is_dark {
        linear_gradient(
            180.0,
            linear_color_stop(hsla(0.0, 0.0, 1.0, 0.10), 0.0),
            linear_color_stop(hsla(0.0, 0.0, 1.0, 0.04), 1.0),
        )
    } else {
        linear_gradient(
            180.0,
            linear_color_stop(hsla(0.0, 0.0, 1.0, 0.97), 0.0),
            linear_color_stop(hsla(220.0 / 360.0, 0.10, 0.96, 0.94), 1.0),
        )
    }
}

fn track_well(palette: &PiPalette) -> Hsla {
    if palette.is_dark {
        hsla(0.0, 0.0, 1.0, 0.08)
    } else {
        hsla(0.0, 0.0, 0.0, 0.06)
    }
}

/// Flat track. On is system blue `#3291FF`. Off is `#E5E5EA` in light mode,
/// and the dark-mode iOS gray so the pill does not read as a light button.
fn switch_track(palette: &PiPalette, enabled: bool) -> Hsla {
    if enabled {
        palette.accent
    } else if palette.is_dark {
        rgb(0x39393d).into()
    } else {
        rgb(0xe5e5ea).into()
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

/// Clear-glass pill (`glass-button.tsx` fallback). Callers chain `.small()`, `.label()`, `.on_click()`.
#[derive(IntoElement)]
pub struct GlassButton {
    id: ElementId,
    palette: PiPalette,
    label: SharedString,
    icon: Option<IconName>,
    height: GlassHeight,
    emphasis: bool,
    full_width: bool,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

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

/// Same clear pill as [`glass_button`], with the accent label (`#3291FF`) for 发送 / 保存 / 完成.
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

    /// 32px. The compact size used by modal actions.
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

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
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

        // One spring, one pixel. Hover does not resize the pill.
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
        // `sm` in glass-button.tsx: h-8, px-4, gap-1.5.
        let pad_x = if icon_only { 0.0 } else { 16.0 };
        let text = if self.emphasis {
            self.palette.accent
        } else {
            self.palette.text_primary
        };
        let fill = button_fill(&self.palette, false);
        let fill_hover = button_fill(&self.palette, true);
        let on_click = self.on_click.clone();

        div()
            .id(id)
            .when(self.full_width, |this| this.w_full().flex_1())
            .when(icon_only && !self.full_width, |this| this.w(px(base)))
            .flex_shrink_0()
            .h(px(base))
            .mt(px(sink))
            .px(px(pad_x))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .bg(fill)
            .border_1()
            .border_color(button_border(&self.palette))
            // CSS `shadow-sm`. GPUI's `shadow_sm` blurs about twice as wide as
            // that class, which halos a 32px pill, so this uses the tighter step.
            .shadow_xs()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(text)
            .opacity(if enabled { 1.0 } else { 0.4 })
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
    on_click: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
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

/// One track, one thumb. The thumb slides; the labels do not each paint their own pill.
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
            palette.lg_surface_elevated
        } else {
            hsla(0.0, 0.0, 1.0, 0.98)
        };

        div()
            .id(id)
            .flex_shrink_0()
            .h(px(GLASS_H_SM))
            .p(px(2.0))
            .rounded_full()
            .bg(track_well(&palette))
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
                            .p(px(1.0))
                            .rounded_full()
                            .bg(lg_specular_border_bg(&palette))
                            .child(
                                div()
                                    .size_full()
                                    .rounded_full()
                                    .bg(thumb)
                                    .shadow_xs(),
                            ),
                    )
                    .child(
                        div().flex().size_full().children(self.segments.into_iter().enumerate().map(
                            |(idx, segment)| {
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
                                    .rounded_full()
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
                            },
                        )),
                    ),
            )
    }
}

/// Knob flips across a 40×24 track. Resting size stays under the 32px glass button.
#[derive(IntoElement)]
pub struct GlassSwitch {
    id: ElementId,
    enabled: bool,
    palette: PiPalette,
    on_click: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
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
                    // Hairline only, so the white knob stays visible on `#E5E5EA`.
                    .border_1()
                    .border_color(hsla(0.0, 0.0, 0.0, 0.10)),
            )
    }
}

/// Search field. The clear control is a fixed circle while the field has text.
#[derive(IntoElement)]
pub struct GlassSearch {
    id: ElementId,
    palette: PiPalette,
    has_text: bool,
    height: f32,
    full_width: bool,
    width: Option<f32>,
    field: AnyElement,
    on_clear: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>,
    on_activate: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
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

    /// The whole field is the click target (titlebar opens the command search).
    pub fn on_activate(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_activate = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for GlassSearch {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let drop = (self.height - 10.0).clamp(18.0, 28.0);
        let show_clear = self.has_text;
        let on_clear = self.on_clear.clone();
        let on_activate = self.on_activate.clone();
        let muted = self.palette.text_muted;
        let reserve = if show_clear { drop } else { 0.0 };

        div()
            .id(id.clone())
            .when(self.full_width, |this| this.w_full())
            .when_some(self.width, |this, width| this.w(px(width)))
            .h(px(self.height))
            .flex_shrink_0()
            .p(px(1.0))
            .rounded_full()
            .bg(lg_specular_border_bg(&self.palette))
            .when(on_activate.is_some(), |this| this.cursor_pointer())
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .when_some(on_activate, |this, handler| {
                this.on_click(move |event, window, cx| handler(event, window, cx))
            })
            .child(
                div()
                    .relative()
                    .size_full()
                    .rounded_full()
                    .bg(face_fill(&self.palette))
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .pl(px(12.0))
                    .pr(px(8.0 + reserve))
                    .text_xs()
                    .text_color(muted)
                    .child(Icon::new(IconName::Search).size(px(14.0)).text_color(muted))
                    .child(div().flex_1().min_w_0().child(self.field))
                    .when(show_clear, |this| {
                        let clear_id = child_id(&id, "clear");
                        this.child(
                            div()
                                .id(clear_id)
                                .absolute()
                                .right(px(5.0))
                                .top(px(((self.height - drop) / 2.0).max(0.0)))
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
                    }),
            )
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
    fn clear_button_fill_is_flat_frost() {
        let light = PiPalette::from_mode(false);
        let fill = button_fill(&light, false);
        let hover = button_fill(&light, true);
        assert!((fill.a - 0.60).abs() < 1e-4, "rest alpha {}", fill.a);
        assert!(fill.s < 0.01, "fill is not a tinted gradient");
        assert!((fill.l - 1.0).abs() < 1e-4);
        assert!(hover.a > fill.a, "hover is a static fill change");
        let border = button_border(&light);
        assert!((border.a - 0.10).abs() < 1e-4);
        assert!(border.s < 0.01);

        let dark = PiPalette::from_mode(true);
        let dark_fill = button_fill(&dark, false);
        assert!((dark_fill.a - 0.10).abs() < 1e-4);
        assert!((button_border(&dark).a - 0.15).abs() < 1e-4);
    }

    #[test]
    fn control_sizes_and_gap_match_the_spec() {
        assert_eq!([GLASS_H_SM, GLASS_H_MD, GLASS_H_LG], [32.0, 40.0, 48.0]);
        assert!(GLASS_GAP >= 8.0);
    }

    #[test]
    fn switch_is_a_small_settings_control() {
        assert_eq!([SWITCH_W, SWITCH_H, KNOB, SWITCH_PAD], [40.0, 24.0, 20.0, 2.0]);
        assert!(SWITCH_H < GLASS_H_SM);
        assert!(((SWITCH_H - KNOB) / 2.0 - SWITCH_PAD).abs() < 1e-4);
        assert!(SWITCH_W - KNOB - SWITCH_PAD * 2.0 > 0.0);

        let light = PiPalette::from_mode(false);
        assert_eq!(switch_track(&light, true), rgb(0x3291ff).into());
        assert_eq!(switch_track(&light, false), rgb(0xe5e5ea).into());
        assert_eq!(switch_knob(), hsla(0.0, 0.0, 1.0, 1.0));

        let dark = PiPalette::from_mode(true);
        assert_eq!(switch_track(&dark, true), rgb(0x3291ff).into());
        assert_eq!(switch_track(&dark, false), rgb(0x39393d).into());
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
