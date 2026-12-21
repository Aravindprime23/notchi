//! Dibuja la mascota "Bolitas" (spec de avisos y HUDs, 5.3; D101) sobre el
//! cuerpo del notch cerrado, de 150×30: dos ojos redondos con pupila,
//! mofletes en el coral del Pomodoro, ojos en arco al dormir y al saludar.

use crate::ui::Ui;
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::mascot::Pose;

/// Distancia de cada ojo al centro, radio del ojo y de la pupila (dp).
const EYE_DX: f32 = 12.0;
const EYE_R: f32 = 5.3;
const PUPIL_R: f32 = 2.4;
/// Desplazamiento de la pupila: el de reposo y el de mirar a un lado.
const PUPIL_DX: f32 = 0.7;
const LOOK_DX: f32 = 1.3;
/// Mofletes: distancia al centro, bajada y tamaño.
const CHEEK_DX: f32 = 23.0;
const CHEEK_DY: f32 = 6.0;
const CHEEK_W: f32 = 5.4;
const CHEEK_H: f32 = 3.0;
/// Grosor de los ojos en arco y del ojo cerrado en un parpadeo.
const ARC_W: f32 = 1.8;

pub fn draw_mascot(ui: &mut Ui, body: Rect, pose: Pose) {
    let c = body.center();
    let cy = c.y - 1.0;
    let white = Color::white(0.96);
    for side in [-1.0f32, 1.0] {
        let ex = c.x + side * EYE_DX;
        if pose.smile > 0.5 {
            // ◠: la parte de arriba de un círculo cuyo centro queda debajo.
            ui.c.arc(Point::new(ex, cy + 4.5), 6.0, 0.84, 0.32, white, ARC_W);
        } else if pose.asleep > 0.5 {
            // ‿: la parte de abajo de un círculo cuyo centro queda encima.
            ui.c.arc(
                Point::new(ex, cy - 4.5),
                6.0,
                0.34,
                0.32,
                white.with_alpha(0.96 * pose.asleep),
                ARC_W,
            );
        } else if pose.open < 0.15 {
            ui.c.line(Point::new(ex - EYE_R, cy), Point::new(ex + EYE_R, cy), white, ARC_W);
        } else {
            let h = (2.0 * EYE_R * pose.open).max(1.6);
            ui.c.fill_rrect(Rect::new(ex - EYE_R, cy - h / 2.0, 2.0 * EYE_R, h), EYE_R.min(h / 2.0), white);
            if pose.open > 0.6 {
                let px = ex + PUPIL_DX + pose.look * LOOK_DX;
                ui.c.fill_circle(Point::new(px, cy + 0.5), PUPIL_R, Color::black(1.0));
            }
        }
        let cheek = Rect::from_center(Point::new(c.x + side * CHEEK_DX, cy + CHEEK_DY), CHEEK_W, CHEEK_H);
        ui.c.fill_rrect(cheek, CHEEK_H / 2.0, palette::FOCUS.with_alpha(pose.cheeks));
    }
    if pose.asleep > 0.99 {
        let st = crate::gfx::TextStyle::new(8.0).color(Color::white(0.6));
        ui.c.text("z", Rect::new(c.x + 28.0, body.y + 1.0, 8.0, 10.0), &st);
    }
}
