//! The window's own title bar: the system's is replaced so that it has the colours of the program and
//! room for the menus. On macOS the system's round buttons stay, over the bar.

use super::*;
use egui::{CursorIcon, Rect, ResizeDirection, Sense, Stroke, ViewportCommand};

const MAC: bool = cfg!(target_os = "macos");
/// Room for the buttons of macOS at the left end of the bar.
const LIGHTS: f32 = 70.0;
pub const HEIGHT: f32 = 34.0;
const BUTTON: f32 = 46.0;
/// How far from the edge of the window the pointer can take hold of it.
const EDGE: f32 = 5.0;

/// Takes the system's bar away.
pub fn without_system_bar(viewport: egui::ViewportBuilder) -> egui::ViewportBuilder {
    if MAC {
        viewport
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
    } else {
        viewport.with_decorations(false)
    }
}

fn fills_screen(ctx: &egui::Context) -> bool {
    ctx.input(|input| {
        let window = input.viewport();
        window.maximized == Some(true) || window.fullscreen == Some(true)
    })
}

fn handed_over() -> egui::Id {
    egui::Id::new("pointer_handed_over")
}

/// Gives the pressed pointer to the system, to move or resize the window.
fn hand_over(ctx: &egui::Context, to: ViewportCommand) {
    ctx.send_viewport_cmd(to);
    ctx.data_mut(|data| data.insert_temp(handed_over(), true));
    ctx.request_repaint();
}

/// The system keeps the release of a pointer it was given. Without one, the next click would be lost.
pub fn release_pointer(ctx: &egui::Context, input: &mut egui::RawInput) {
    if ctx.data_mut(|data| data.remove_temp::<bool>(handed_over())).is_none() {
        return;
    }
    if let Some(pos) = ctx.pointer_latest_pos() {
        let release = egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: input.modifiers,
        };
        input.events.insert(0, release);
    }
}

/// Makes a bar move the window and draws the window's buttons at its right end. To be called before
/// the content of the bar, which then gets the clicks. Returns the part that is free for the content.
pub fn title_bar(ui: &mut egui::Ui, bar: Rect) -> Rect {
    let ctx = ui.ctx().clone();
    if ctx.memory(|memory| memory.top_modal_layer().is_none()) {
        return controls(ui, bar);
    }
    // A dialog takes all clicks below it, but the window can still be moved and closed.
    egui::Area::new(egui::Id::new("title_bar_over_dialog"))
        .order(egui::Order::Tooltip)
        .fixed_pos(bar.min)
        .show(&ctx, |ui| {
            ui.allocate_rect(bar, Sense::hover());
            controls(ui, bar)
        })
        .inner
}

fn controls(ui: &mut egui::Ui, bar: Rect) -> Rect {
    let ctx = ui.ctx().clone();
    // Not Sense::click, which would show the hand.
    let handle = ui.interact(bar, ui.id().with("title_bar"), Sense::drag());
    let toggle = ViewportCommand::Maximized(!fills_screen(&ctx));
    if handle.hovered() && ctx.input(|input| input.pointer.button_double_clicked(egui::PointerButton::Primary)) {
        ctx.send_viewport_cmd(toggle.clone());
    } else if handle.dragged_by(egui::PointerButton::Primary)
        && ctx.input(|input| input.pointer.is_decidedly_dragging())
    {
        hand_over(&ctx, ViewportCommand::StartDrag);
    }
    if MAC {
        let lights = if ctx.input(|input| input.viewport().fullscreen == Some(true)) {
            0.0
        } else {
            LIGHTS
        };
        return bar.with_min_x(bar.left() + lights);
    }

    let mut right = bar.right();
    for (name, then) in [
        ("Close", ViewportCommand::Close),
        (if fills_screen(&ctx) { "Restore" } else { "Maximize" }, toggle),
        ("Minimize", ViewportCommand::Minimized(true)),
    ] {
        let rect = Rect::from_min_max(egui::pos2(right - BUTTON, bar.top()), egui::pos2(right, bar.bottom()));
        right -= BUTTON;
        let button = ui.interact(rect, ui.id().with(("window_button", right as i32)), Sense::click());
        button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
        let close = name == "Close";
        let painter = ui.painter();
        if button.hovered() {
            let fill = if close {
                egui::Color32::from_rgb(196, 43, 28)
            } else {
                theme().control
            };
            painter.rect_filled(rect, 0.0, fill);
        }
        let color = match button.hovered() {
            true if close => egui::Color32::WHITE,
            true => theme().bright,
            false => theme().text,
        };
        let line = Stroke::new(1.0_f32, color);
        let sign = Rect::from_center_size(rect.center().round(), egui::vec2(10.0, 10.0));
        let square = |rect| painter.rect_stroke(rect, 0.0, line, egui::StrokeKind::Middle);
        match name {
            "Close" => {
                painter.line_segment([sign.left_top(), sign.right_bottom()], line);
                painter.line_segment([sign.right_top(), sign.left_bottom()], line);
            }
            "Maximize" => {
                square(sign);
            }
            "Restore" => {
                let front = Rect::from_min_max(sign.min + egui::vec2(0.0, 2.0), sign.max - egui::vec2(2.0, 0.0));
                square(front);
                let back = [
                    front.left_top() + egui::vec2(2.0, 0.0),
                    sign.left_top() + egui::vec2(2.0, 0.0),
                    sign.right_top(),
                    sign.right_bottom() - egui::vec2(0.0, 2.0),
                    front.right_bottom() - egui::vec2(0.0, 2.0),
                ];
                painter.add(egui::Shape::line(back.to_vec(), line));
            }
            _ => {
                painter.hline(sign.x_range(), sign.center().y, line);
            }
        }
        if button.clicked() {
            ctx.send_viewport_cmd(then);
        }
    }
    bar.with_max_x(right)
}

/// Lets the edges of the window be dragged to resize it, and draws its outline.
pub fn window_edges(ctx: &egui::Context) {
    if MAC || fills_screen(ctx) {
        return;
    }
    let window = ctx.screen_rect();
    let outline = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("window_outline"));
    ctx.layer_painter(outline).rect_stroke(
        window,
        0.0,
        Stroke::new(1.0_f32, theme().line),
        egui::StrokeKind::Inside,
    );
    let corner = 2.0 * EDGE;
    let (l, r, t, b) = (window.left(), window.right(), window.top(), window.bottom());
    let zone = |x0, y0, x1, y1| Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
    use ResizeDirection::*;
    for (direction, rect, cursor) in [
        (
            North,
            zone(l + corner, t, r - corner, t + EDGE),
            CursorIcon::ResizeNorth,
        ),
        (
            South,
            zone(l + corner, b - EDGE, r - corner, b),
            CursorIcon::ResizeSouth,
        ),
        (West, zone(l, t + corner, l + EDGE, b - corner), CursorIcon::ResizeWest),
        (East, zone(r - EDGE, t + corner, r, b - corner), CursorIcon::ResizeEast),
        (
            NorthWest,
            zone(l, t, l + corner, t + corner),
            CursorIcon::ResizeNorthWest,
        ),
        (NorthEast, zone(r - EDGE, t, r, t + EDGE), CursorIcon::ResizeNorthEast),
        (
            SouthWest,
            zone(l, b - corner, l + corner, b),
            CursorIcon::ResizeSouthWest,
        ),
        (
            SouthEast,
            zone(r - corner, b - corner, r, b),
            CursorIcon::ResizeSouthEast,
        ),
    ] {
        let area = egui::Area::new(egui::Id::new(("window_edge", cursor as u8)))
            .order(egui::Order::Tooltip)
            .constrain(false)
            .fixed_pos(rect.min)
            .show(ctx, |ui| ui.allocate_response(rect.size(), Sense::drag()));
        if area.inner.hovered() {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|input| input.pointer.primary_pressed()) {
                hand_over(ctx, ViewportCommand::BeginResize(direction));
            }
        }
    }
}

/// The program's icon, "size" points wide.
pub fn logo(ui: &mut egui::Ui, size: f32) -> egui::Response {
    let texture = icons::logo(ui.ctx(), size * ui.ctx().pixels_per_point() < 32.0);
    ui.add(egui::Image::new(&texture).fit_to_exact_size(egui::vec2(size, size)))
}
