use eframe::egui::{self, Color32, DragValue, Id, RichText, Stroke, TextEdit, Ui};

use crate::editor::EditCx;
use crate::editor::asset_picker::AssetKind;
use crate::model::expr::Expr;
use crate::model::num::Num;
use crate::model::pos::Pos;
use crate::model::rgb::Rgb;
use crate::model::scope::Scope;

const EXPR_WIDTH: f32 = 110.;

/// Why `src` can not be used as an expression here, if it can not
pub fn expr_error(src: &str, cx: &EditCx) -> Result<Expr, String> {
    let expr = Expr::parse(src).map_err(|e| e.to_string())?;
    if let Some(unknown) = expr.free_vars().iter().find(|v| !cx.visible.contains(*v)) {
        return Err(format!("unknown variable `{}`", unknown));
    }
    Ok(expr)
}

/// Text edited in a field whose model value only takes valid text. The model
/// keeps its last valid value while the field shows what is being typed.
fn buffered_text(
    ui: &mut Ui,
    id: Id,
    model: &str,
    width: f32,
    validate: impl Fn(&str) -> Result<(), String>,
) -> Option<String> {
    let mut text = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| model.to_string());
    let error = validate(&text).err();
    let mut response = ui.add(
        TextEdit::singleline(&mut text)
            .id(id)
            .desired_width(width)
            // Grid columns size to the last frame's content, so without a
            // minimum the field never grows past the first frame's width
            .min_size(egui::vec2(width, 0.))
            .font(egui::TextStyle::Monospace),
    );
    if let Some(err) = &error {
        ui.painter().rect_stroke(
            response.rect.expand(1.),
            2.,
            Stroke::new(1.5, Color32::from_rgb(220, 60, 60)),
            egui::StrokeKind::Outside,
        );
        response = response.on_hover_text(err);
    }
    let committed = (response.changed() && validate(&text).is_ok()).then(|| text.clone());
    if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
    } else {
        // Not being edited, so show the model, which may have been changed
        // elsewhere, e.g. by loading a scene
        ui.data_mut(|d| d.remove::<String>(id));
    }
    committed
}

/// A number, as a draggable value or, toggled with ƒx, as an expression.
pub fn num_edit(ui: &mut Ui, num: &mut Num, cx: &EditCx) -> bool {
    num_edit_min(ui, num, cx, f64::NEG_INFINITY)
}

/// A [`num_edit`] that can not be dragged or typed below `min`. An
/// expression can still go below it, which its preview shows.
pub fn num_edit_min(ui: &mut Ui, num: &mut Num, cx: &EditCx, min: f64) -> bool {
    num_edit_impl(ui, num, cx, min, None)
}

/// `drag_width` sizes a plain number's field, which otherwise fits its value
fn num_edit_impl(
    ui: &mut Ui,
    num: &mut Num,
    cx: &EditCx,
    min: f64,
    drag_width: Option<f32>,
) -> bool {
    let id = ui.auto_id_with("num");
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        match num {
            Num::Lit(v) => {
                let speed = (v.abs() * 0.01).max(0.01);
                let drag = DragValue::new(v)
                    .speed(speed)
                    .max_decimals(6)
                    .range(min..=f64::INFINITY)
                    // Only what is dragged or typed, so showing a
                    // scene never changes it
                    .clamp_existing_to_range(false);
                let response = match drag_width {
                    Some(w) => ui.add_sized([w, ui.spacing().interact_size.y], drag),
                    None => ui.add(drag),
                };
                changed |= response.changed();
            }
            Num::Expr(e) => {
                let src = e.src().to_string();
                // Grows with the expression, but leaves room for ƒx and the
                // value next to it
                let room = (ui.available_width() - 70.).max(40.);
                let width = (src.chars().count() as f32 * 7.5 + 16.)
                    .max(EXPR_WIDTH)
                    .min(room);
                if let Some(text) =
                    buffered_text(ui, id, &src, width, |t| expr_error(t, cx).map(|_| ()))
                    && let Ok(expr) = expr_error(&text, cx)
                {
                    *num = Num::Expr(expr);
                    changed = true;
                }
            }
        }

        let is_expr = matches!(num, Num::Expr(_));
        if ui
            .selectable_label(is_expr, RichText::new("ƒx").small())
            .on_hover_text(if is_expr {
                "Use a plain number"
            } else {
                "Use an expression, e.g. i * 2 or sin(frameIndex * 0.1)"
            })
            .clicked()
        {
            *num = match num {
                Num::Lit(v) => Num::Expr(Expr::parse(&format!("{}", v)).expect("numbers parse")),
                Num::Expr(_) => Num::Lit(
                    num.eval_scope(cx.preview.unwrap_or(&Scope::builtin(0)))
                        .unwrap_or(0.)
                        .max(min),
                ),
            };
            changed = true;
        }

        if let (Num::Expr(_), Some(scope)) = (&*num, cx.preview)
            && let Ok(v) = num.eval_scope(scope)
        {
            let hint = "Value at the current frame, with loop variables at their first value";
            if v < min {
                ui.label(
                    RichText::new(format!("= {}", round_for_display(v)))
                        .color(Color32::from_rgb(220, 60, 60)),
                )
                .on_hover_text(format!("{}, which is below the minimum {}", hint, min));
            } else {
                ui.label(RichText::new(format!("= {}", round_for_display(v))).weak())
                    .on_hover_text(hint);
            }
        }
    });
    changed
}

fn round_for_display(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

/// Narrowest a plain number's field in a [`triple_edit`] gets
const DRAG_MIN_WIDTH: f32 = 40.;
/// Room for the ƒx toggle after a field
const FX_WIDTH: f32 = 26.;
/// Room for the component label and the ƒx toggle around a field
const COMPONENT_EXTRA_WIDTH: f32 = FX_WIDTH + 10.;

/// Width three numbers need to go side by side, or nothing when they go one
/// per line anyway
pub fn triple_width(ui: &Ui, nums: [&Num; 3]) -> f32 {
    if nums.iter().any(|n| matches!(n, Num::Expr(_))) {
        0.
    } else {
        3. * (DRAG_MIN_WIDTH + COMPONENT_EXTRA_WIDTH) + 2. * ui.spacing().item_spacing.x
    }
}

/// Width a [`rgb_edit`] needs to have its numbers side by side
pub fn rgb_width(ui: &Ui, rgb: &Rgb) -> f32 {
    match triple_width(ui, [&rgb.r, &rgb.g, &rgb.b]) {
        0. => 0.,
        w => w + ui.spacing().interact_size.x + ui.spacing().item_spacing.x,
    }
}

/// Three numbers side by side, sharing the width, or one per line when they
/// do not fit, which an expression never does
fn triple_edit(ui: &mut Ui, nums: [&mut Num; 3], labels: [&str; 3], cx: &EditCx, min: f64) -> bool {
    let needed = triple_width(ui, [&*nums[0], &*nums[1], &*nums[2]]);
    let mut changed = false;
    if needed == 0. || ui.available_width() < needed {
        ui.vertical(|ui| {
            for (n, l) in nums.into_iter().zip(labels) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(l).weak().small());
                    changed |= num_edit_min(ui, n, cx, min);
                });
            }
        });
        return changed;
    }
    let spacing = ui.spacing().item_spacing.x;
    let cell = (ui.available_width() - 2. * spacing) / 3.;
    ui.horizontal(|ui| {
        for (n, l) in nums.into_iter().zip(labels) {
            ui.allocate_ui(egui::vec2(cell, ui.spacing().interact_size.y), |ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                ui.label(RichText::new(l).weak().small());
                let width = ui.available_width() - FX_WIDTH;
                changed |= num_edit_impl(ui, n, cx, min, Some(width.max(DRAG_MIN_WIDTH)));
            });
        }
    });
    changed
}

pub fn pos_edit(ui: &mut Ui, pos: &mut Pos, cx: &EditCx) -> bool {
    triple_edit(
        ui,
        [&mut pos.x, &mut pos.y, &mut pos.z],
        ["x", "y", "z"],
        cx,
        f64::NEG_INFINITY,
    )
}

/// Three numbers, plus a colour picker while they are plain numbers from 0 to 1
pub fn rgb_edit(ui: &mut Ui, rgb: &mut Rgb, cx: &EditCx) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        if let (Num::Lit(r), Num::Lit(g), Num::Lit(b)) = (&rgb.r, &rgb.g, &rgb.b)
            && [*r, *g, *b].iter().all(|c| (0. ..=1.).contains(c))
        {
            let mut color = [*r as f32, *g as f32, *b as f32];
            if ui.color_edit_button_rgb(&mut color).changed() {
                *rgb = Rgb::new(color[0] as f64, color[1] as f64, color[2] as f64);
                changed = true;
            }
        }
        changed |= triple_edit(
            ui,
            [&mut rgb.r, &mut rgb.g, &mut rgb.b],
            ["r", "g", "b"],
            cx,
            0.,
        );
    });
    changed
}

/// A file path, typed or picked with a file dialog
pub fn path_edit(ui: &mut Ui, path: &mut String, kind: AssetKind, cx: &mut EditCx) -> bool {
    let id = ui.auto_id_with("path");
    let mut changed = false;
    ui.horizontal(|ui| {
        changed |= ui
            .add(
                TextEdit::singleline(path)
                    // Leaves room for the … button
                    .desired_width((ui.available_width() - 40.).clamp(40., 220.)),
            )
            .changed();
        if ui.button("…").on_hover_text("Choose a file").clicked() {
            cx.assets.request(id, kind, path);
        }
        if let Some(picked) = cx.assets.take(id) {
            *path = picked.display().to_string();
            changed = true;
        }
    });
    changed
}

/// A name that only changes to valid names
pub fn name_edit(
    ui: &mut Ui,
    name: &mut String,
    width: f32,
    validate: impl Fn(&str) -> Result<(), String>,
) -> bool {
    let id = ui.auto_id_with("name");
    match buffered_text(ui, id, name, width, validate) {
        Some(text) => {
            *name = text;
            true
        }
        None => false,
    }
}
