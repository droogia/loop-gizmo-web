//! Ported from loop-gizmo-app `plugin/src/widgets.rs` at commit 91c3eb19 (app 1.1).
//! Web changes: parameters from `crate::params` (stand-ins for nih-plug's).
//!
//! Panel widgets painted by hand: knobs, vertical faders, round and pill
//! buttons, plus the shared colours and "raised" drawing helpers.
//!
//! Every widget takes an explicit rect in design coordinates (the panel is laid
//! out absolutely, like the hardware), so nothing drifts as rows fill up.

use crate::params::{FloatParam, ParamSetter};
use egui::{self, Color32, FontId, Pos2, Rect, Response, Sense, Stroke, Vec2};

pub const ACCENT: Color32 = Color32::from_rgb(0xff, 0xb0, 0x00);
pub const C_REC: Color32 = Color32::from_rgb(0xff, 0x30, 0x30);
pub const C_DUB: Color32 = Color32::from_rgb(0xff, 0xcc, 0x00);
pub const C_PLAY: Color32 = Color32::from_rgb(0x2f, 0xe0, 0x5a);
pub const C_WAIT: Color32 = Color32::from_rgb(0xff, 0x8a, 0x00);
pub const C_STOP: Color32 = Color32::from_rgb(0x88, 0x88, 0x88);
pub const TXT: Color32 = Color32::from_gray(0xee);
pub const LABEL: Color32 = Color32::from_gray(0x9a);
/// Text of a control that works but is unavailable right now.
pub const TXT_DISABLED: Color32 = Color32::from_gray(0x6a);
/// Text of a control that is not implemented yet (darker than disabled).
pub const TXT_NOT_YET: Color32 = Color32::from_gray(0x44);

/// Knob sensitivity per point of vertical drag (Shift: fine).
const KNOB_SENS: f32 = 0.005;
const KNOB_SENS_FINE: f32 = 0.001;
const KNOB_WHEEL_STEP: f32 = 0.02;
const FADER_WHEEL_STEP: f32 = 0.03;

/// How a control looks and reacts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Avail {
    /// Normal.
    On,
    /// Implemented but unavailable now (greyed; still clickable, so the LCD
    /// can explain why).
    Disabled,
    /// Not implemented yet (dark grey).
    NotYet,
}

impl Avail {
    pub fn text(self) -> Color32 {
        match self {
            Avail::On => TXT,
            Avail::Disabled => TXT_DISABLED,
            Avail::NotYet => TXT_NOT_YET,
        }
    }
}

// ---------------------------------------------------------------- drawing helpers

/// Vertical gradient mesh over `rect` (colours are premultiplied).
pub fn gradient_shape(rect: Rect, top: Color32, bottom: Color32) -> egui::Shape {
    let mut m = egui::Mesh::default();
    m.colored_vertex(rect.left_top(), top);
    m.colored_vertex(rect.right_top(), top);
    m.colored_vertex(rect.left_bottom(), bottom);
    m.colored_vertex(rect.right_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(1, 3, 2);
    egui::Shape::mesh(m)
}

pub fn vgradient(p: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    p.add(gradient_shape(rect, top, bottom));
}

/// A raised rounded panel: soft drop shadow, vertical gradient body (inset
/// by the corner radius so the corners stay round), light top edge.
pub fn raised_shapes(r: Rect, radius: f32, top: Color32, bottom: Color32) -> egui::Shape {
    let shadow = egui::epaint::Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: Color32::from_black_alpha(150),
    };
    egui::Shape::Vec(vec![
        egui::Shape::from(shadow.as_shape(r, radius)),
        egui::Shape::rect_filled(r, radius, bottom),
        gradient_shape(
            Rect::from_min_max(
                r.min + Vec2::new(0.0, radius),
                r.max - Vec2::new(0.0, radius),
            ),
            top,
            bottom,
        ),
        egui::Shape::rect_filled(
            Rect::from_min_max(r.min, egui::pos2(r.max.x, r.min.y + radius)),
            egui::CornerRadius {
                nw: radius as u8,
                ne: radius as u8,
                sw: 0,
                se: 0,
            },
            top,
        ),
        egui::Shape::line_segment(
            [
                r.left_top() + Vec2::new(radius, 0.5),
                r.right_top() + Vec2::new(-radius, 0.5),
            ],
            Stroke::new(1.0f32, Color32::from_white_alpha(40)),
        ),
    ])
}

/// Text centred in `rect`, one or more lines.
pub fn centred_text(p: &egui::Painter, c: Pos2, text: &str, size: f32, color: Color32) {
    let lines: Vec<&str> = text.split('\n').collect();
    let lh = size * 1.12;
    let y0 = c.y - lh * (lines.len() as f32 - 1.0) / 2.0;
    for (i, l) in lines.iter().enumerate() {
        p.text(
            egui::pos2(c.x, y0 + i as f32 * lh),
            egui::Align2::CENTER_CENTER,
            *l,
            FontId::proportional(size),
            color,
        );
    }
}

/// Bold-looking text: egui has no bold proportional face, so draw it twice.
pub fn bold_text(p: &egui::Painter, c: Pos2, text: &str, size: f32, color: Color32) {
    centred_text(p, c, text, size, color);
    centred_text(p, c + Vec2::new(0.6, 0.0), text, size, color);
}

/// Wheel steps over a hovered widget this frame: +1 up, −1 down, 0 none.
pub fn wheel_steps(ui: &egui::Ui, resp: &Response) -> i32 {
    if !resp.hovered() {
        return 0;
    }
    let dy = ui.input(|i| i.raw_scroll_delta.y);
    if dy > 0.0 {
        1
    } else if dy < 0.0 {
        -1
    } else {
        0
    }
}

// ---------------------------------------------------------------- knob

/// Result of one frame of a knob or fader.
#[derive(Default, Clone, Copy)]
pub struct Change {
    /// New value 0..1, if the user changed it this frame.
    pub value: Option<f32>,
    /// A drag gesture started / ended this frame.
    pub begin: bool,
    pub end: bool,
}

/// A rotary knob in `rect` (square), value 0..1. Vertical drag (Shift: fine),
/// mouse wheel, double-click resets to `default`.
pub fn knob(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: Rect,
    value: f32,
    default: f32,
    avail: Avail,
) -> (Response, Change) {
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let mut ch = Change::default();
    let fine = ui.input(|i| i.modifiers.shift);
    if resp.drag_started() {
        ch.begin = true;
    }
    if resp.dragged() {
        let dy = resp.drag_delta().y;
        if dy != 0.0 {
            let sens = if fine { KNOB_SENS_FINE } else { KNOB_SENS };
            ch.value = Some((value - dy * sens).clamp(0.0, 1.0));
        }
    }
    if resp.drag_stopped() {
        ch.end = true;
    }
    let w = wheel_steps(ui, &resp);
    if w != 0 {
        ch.value = Some((value + w as f32 * KNOB_WHEEL_STEP).clamp(0.0, 1.0));
        ch.begin = true;
        ch.end = true;
    }
    if resp.double_clicked() {
        ch.value = Some(default);
        ch.begin = true;
        ch.end = true;
    }
    paint_knob(
        ui.painter(),
        rect,
        ch.value.unwrap_or(value),
        avail,
        resp.hovered(),
    );
    (resp, ch)
}

fn paint_knob(p: &egui::Painter, rect: Rect, v: f32, avail: Avail, hovered: bool) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) / 2.0;
    // drop shadow
    for i in 0..6 {
        let f = i as f32 / 6.0;
        p.circle_filled(
            c + Vec2::new(0.0, r * 0.10),
            r * (1.06 - 0.05 * f),
            Color32::from_black_alpha(22),
        );
    }
    // body: radial shading, lit from the upper left
    p.circle_filled(c, r, Color32::from_gray(0x0a));
    p.circle_filled(c, r - 2.0, Color32::from_rgb(0x1a, 0x1b, 0x1e));
    let lc = c + Vec2::new(-r * 0.2, -r * 0.3);
    // additive light, brightest towards `lc` (radial-gradient look)
    for i in 0..10 {
        let f = i as f32 / 10.0;
        p.circle_filled(
            c + (lc - c) * f,
            (r - 2.0) * (1.0 - 0.75 * f),
            Color32::from_rgba_premultiplied(6, 6, 7, 0),
        );
    }
    p.circle_stroke(
        c,
        r * 0.88,
        Stroke::new(r * 0.1, Color32::from_black_alpha(40)),
    );
    if hovered {
        p.circle_stroke(
            c,
            r - 1.0,
            Stroke::new(1.0f32, Color32::from_white_alpha(30)),
        );
    }
    // pointer line from 8 % to 38 % of the radius from the rim
    let a = (-135.0 + v.clamp(0.0, 1.0) * 270.0).to_radians();
    let dir = Vec2::new(a.sin(), -a.cos());
    let col = match avail {
        Avail::On => Color32::from_gray(0xee),
        Avail::Disabled => Color32::from_gray(0x70),
        Avail::NotYet => Color32::from_gray(0x40),
    };
    p.line_segment(
        [c + dir * r * 0.30, c + dir * r * 0.84],
        Stroke::new((r * 0.075).max(2.5), col),
    );
}

/// A knob bound to a host parameter (0..1 range): drags are reported to the
/// host as one gesture, wheel / double-click as single changes.
pub fn param_knob(
    ui: &mut egui::Ui,
    rect: Rect,
    param: &FloatParam,
    setter: &ParamSetter,
) -> Response {
    let id = egui::Id::new(("knob", param.name()));
    let v = param.unmodulated_normalized_value();
    let d = param.default_normalized_value();
    let (resp, ch) = knob(ui, id, rect, v, d, Avail::On);
    apply_param(param, setter, ch);
    resp
}

pub fn apply_param(param: &FloatParam, setter: &ParamSetter, ch: Change) {
    if ch.begin {
        setter.begin_set_parameter(param);
    }
    if let Some(v) = ch.value {
        setter.set_parameter_normalized(param, v);
    }
    if ch.end {
        setter.end_set_parameter(param);
    }
}

// ---------------------------------------------------------------- fader

/// A vertical fader in `rect`: click or drag anywhere sets the level, wheel
/// steps it, double-click resets.
pub fn fader(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: Rect,
    value: f32,
    default: f32,
) -> (Response, Change) {
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let mut ch = Change::default();
    let top = rect.top() + rect.height() * 0.08;
    let span = rect.height() * 0.84;
    let from_y = |y: f32| (1.0 - (y - top) / span).clamp(0.0, 1.0);
    // One host gesture from press to release (egui's click/drag split would
    // leave a press held still without a matching end).
    let gid = id.with("gesture");
    let active = ui.data(|d| d.get_temp::<bool>(gid)).unwrap_or(false);
    let down = resp.is_pointer_button_down_on() || resp.dragged();
    if down {
        if let Some(pos) = resp.interact_pointer_pos() {
            let v = from_y(pos.y);
            if !active {
                ch.begin = true;
                ui.data_mut(|d| d.insert_temp(gid, true));
            }
            if (v - value).abs() > 1e-6 || ch.begin {
                ch.value = Some(v);
            }
        }
    } else if active {
        ch.end = true;
        ui.data_mut(|d| d.insert_temp(gid, false));
    } else if resp.clicked() {
        // press and release within one frame: a complete gesture
        if let Some(pos) = resp.interact_pointer_pos() {
            ch.value = Some(from_y(pos.y));
            ch.begin = true;
            ch.end = true;
        }
    }
    let w = wheel_steps(ui, &resp);
    if w != 0 && !active {
        ch.value = Some((value + w as f32 * FADER_WHEEL_STEP).clamp(0.0, 1.0));
        ch.begin = true;
        ch.end = true;
    }
    if resp.double_clicked() {
        ch.value = Some(default);
        // inside the gesture opened by the press, or a gesture of its own
        if !active && !ch.begin {
            ch.begin = true;
            ch.end = true;
        }
    }
    let v = ch.value.unwrap_or(value);
    let p = ui.painter();
    // slot
    let slot = Rect::from_center_size(
        egui::pos2(rect.center().x, rect.center().y),
        Vec2::new(6.0, span),
    );
    p.rect_filled(slot, 3.0, Color32::from_gray(0x08));
    p.line_segment(
        [
            slot.right_top() + Vec2::new(1.0, 2.0),
            slot.right_bottom() + Vec2::new(1.0, -2.0),
        ],
        Stroke::new(1.0f32, Color32::from_white_alpha(18)),
    );
    // cap
    let cy = top + (1.0 - v) * span;
    let cap = Rect::from_center_size(
        egui::pos2(rect.center().x, cy),
        Vec2::new(rect.width(), 26.0),
    );
    p.add(raised_shapes(
        cap,
        4.0,
        Color32::from_gray(0x5a),
        Color32::from_gray(0x2c),
    ));
    p.line_segment(
        [
            egui::pos2(cap.left() + 5.0, cy),
            egui::pos2(cap.right() - 5.0, cy),
        ],
        Stroke::new(3.0f32, Color32::from_gray(0xe8)),
    );
    if resp.hovered() {
        p.rect_stroke(
            cap,
            4.0,
            Stroke::new(1.0f32, Color32::from_white_alpha(40)),
            egui::StrokeKind::Inside,
        );
    }
    (resp, ch)
}

pub fn param_fader(
    ui: &mut egui::Ui,
    rect: Rect,
    param: &FloatParam,
    setter: &ParamSetter,
) -> Response {
    let id = egui::Id::new(("fader", param.name()));
    let v = param.unmodulated_normalized_value();
    let d = param.default_normalized_value();
    let (resp, ch) = fader(ui, id, rect, v, d);
    apply_param(param, setter, ch);
    resp
}

// ---------------------------------------------------------------- buttons

/// What a round button shows.
#[derive(Clone, Copy)]
pub enum Icon<'a> {
    Text(&'a str),
    Stop,
    Cross,
    Dot,
    Left,
    Right,
}

/// Shared look of round and pill buttons: dark raised body with a light rim;
/// `lit` turns the rim amber with a soft glow (LED).
fn paint_button_body(
    p: &egui::Painter,
    rect: Rect,
    radius: f32,
    lit: bool,
    pressed: bool,
    hovered: bool,
    avail: Avail,
) {
    if lit {
        for i in 0..5 {
            p.rect_filled(
                rect.expand(1.0 + i as f32 * 1.6),
                radius + 1.0 + i as f32 * 1.6,
                ACCENT.gamma_multiply(0.07),
            );
        }
    } else {
        p.add(
            egui::epaint::Shadow {
                offset: [0, 3],
                blur: 8,
                spread: 0,
                color: Color32::from_black_alpha(140),
            }
            .as_shape(rect, radius),
        );
    }
    let (top, bottom) = if pressed {
        (Color32::from_gray(0x16), Color32::from_gray(0x22))
    } else if hovered && avail != Avail::NotYet {
        (Color32::from_gray(0x36), Color32::from_gray(0x1c))
    } else {
        (Color32::from_gray(0x2c), Color32::from_gray(0x16))
    };
    p.rect_filled(rect, radius, bottom);
    // top half sheen (inset so the corners stay round)
    let inner = rect.shrink(2.0);
    let sheen = Rect::from_min_max(
        inner.min + Vec2::new(radius * 0.5, 0.0),
        egui::pos2(inner.max.x - radius * 0.5, inner.center().y),
    );
    p.add(gradient_shape(
        sheen,
        top.gamma_multiply(0.9),
        Color32::TRANSPARENT,
    ));
    let rim = if lit {
        Stroke::new(2.5f32, ACCENT)
    } else {
        match avail {
            Avail::On => Stroke::new(2.0f32, Color32::from_gray(0xd8)),
            Avail::Disabled => Stroke::new(2.0f32, Color32::from_gray(0x60)),
            Avail::NotYet => Stroke::new(1.5f32, Color32::from_gray(0x38)),
        }
    };
    p.rect_stroke(rect.shrink(1.0), radius, rim, egui::StrokeKind::Inside);
}

/// A round button (circle inside `rect`).
pub fn round_button(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: Rect,
    icon: Icon,
    lit: bool,
    avail: Avail,
) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let r = rect.width().min(rect.height()) / 2.0;
    let c = rect.center();
    let sq = Rect::from_center_size(c, Vec2::splat(2.0 * r));
    let pressed = resp.is_pointer_button_down_on();
    let p = ui.painter();
    paint_button_body(p, sq, r, lit, pressed, resp.hovered(), avail);
    let fg = if lit { ACCENT } else { avail.text() };
    let u = r * 0.32;
    match icon {
        Icon::Text(t) => bold_text(p, c, t, (r * 0.75).clamp(14.0, 22.0), fg),
        Icon::Stop => {
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(u * 1.5)), 1.5, fg);
        }
        Icon::Cross => {
            let s = Stroke::new(2.5f32, fg);
            p.line_segment([c + Vec2::new(-u, -u), c + Vec2::new(u, u)], s);
            p.line_segment([c + Vec2::new(-u, u), c + Vec2::new(u, -u)], s);
        }
        Icon::Dot => {
            p.circle_filled(c, u * 0.45, fg);
        }
        Icon::Left | Icon::Right => {
            let s = if matches!(icon, Icon::Left) {
                -1.0
            } else {
                1.0
            };
            let tri = vec![
                c + Vec2::new(s * 0.9 * u, 0.0),
                c + Vec2::new(-s * 0.6 * u, -0.85 * u),
                c + Vec2::new(-s * 0.6 * u, 0.85 * u),
            ];
            p.add(egui::Shape::convex_polygon(tri, fg, Stroke::NONE));
        }
    }
    resp
}

/// A pill-shaped button with one or two lines of bold text.
pub fn pill_button(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: Rect,
    text: &str,
    size: f32,
    lit: bool,
    avail: Avail,
) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let pressed = resp.is_pointer_button_down_on();
    let radius = (rect.height() / 2.0).min(28.0);
    let p = ui.painter();
    paint_button_body(p, rect, radius, lit, pressed, resp.hovered(), avail);
    let fg = if lit { ACCENT } else { avail.text() };
    bold_text(p, rect.center(), text, size, fg);
    resp
}

/// Small square utility button (left strip): bevelled dark grey, no text.
pub fn square_button(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: Rect,
    lit: Option<Color32>,
) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let p = ui.painter();
    let pressed = resp.is_pointer_button_down_on();
    let (top, bottom) = if pressed {
        (Color32::from_gray(0x2a), Color32::from_gray(0x3a))
    } else if resp.hovered() {
        (Color32::from_gray(0x60), Color32::from_gray(0x3a))
    } else {
        (Color32::from_gray(0x52), Color32::from_gray(0x30))
    };
    p.rect_filled(rect, 2.0, bottom);
    vgradient(p, rect.shrink(1.0), top, bottom);
    // bevel: light top/left, dark bottom/right
    let hi = Stroke::new(
        1.0f32,
        Color32::from_white_alpha(if pressed { 10 } else { 50 }),
    );
    let lo = Stroke::new(
        1.0f32,
        Color32::from_black_alpha(if pressed { 40 } else { 140 }),
    );
    p.line_segment([rect.left_top(), rect.right_top()], hi);
    p.line_segment([rect.left_top(), rect.left_bottom()], hi);
    p.line_segment([rect.left_bottom(), rect.right_bottom()], lo);
    p.line_segment([rect.right_top(), rect.right_bottom()], lo);
    if let Some(c) = lit {
        p.rect_stroke(
            rect.shrink(0.5),
            2.0,
            Stroke::new(1.5f32, c),
            egui::StrokeKind::Inside,
        );
    }
    resp
}

/// Tiny frameless ◀ / ▶ (TRIM): a small triangle in `rect` (the whole rect
/// is the touch / click target), brighter on hover and while pressed.
pub fn mini_arrow(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: Rect,
    left: bool,
    avail: Avail,
) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let g = match avail {
        Avail::On if resp.is_pointer_button_down_on() => 0xe8,
        Avail::On if resp.hovered() => 0xb8,
        Avail::On => 0x78,
        _ => 0x40,
    };
    let c = rect.center();
    let (w, h) = (4.5, 5.0);
    let pts = if left {
        vec![
            c + Vec2::new(-w, 0.0),
            c + Vec2::new(w, -h),
            c + Vec2::new(w, h),
        ]
    } else {
        vec![
            c + Vec2::new(w, 0.0),
            c + Vec2::new(-w, h),
            c + Vec2::new(-w, -h),
        ]
    };
    ui.painter().add(egui::Shape::convex_polygon(
        pts,
        Color32::from_gray(g),
        Stroke::NONE,
    ));
    resp
}
