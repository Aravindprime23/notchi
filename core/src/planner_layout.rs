//! Disposición del planificador (spec del planificador, 6.2) para un cuerpo
//! de `w`×`h` dp: 760×460, o menos si no cabe en la pantalla. Todo en dp
//! relativos a la esquina superior izquierda del cuerpo. En pantallas
//! bajas se pierden filas de las listas, no columnas (D64); en pantallas
//! estrechas el calendario encoge antes que la columna derecha (D72).

use crate::geom::{Point, Rect};

/// Alto de una fila de tarea.
pub const ROW_H: f32 = 26.0;
/// Alto de una opción de un menú desplegable.
pub const MENU_ITEM_H: f32 = 24.0;
/// Alto del encabezado de un día en "Next 7 days".
pub const AGENDA_HEADER_H: f32 = 22.0;
/// Lo que hay que mover el puntero con el botón pulsado para empezar a
/// arrastrar una fila (D74).
pub const DRAG_START: f32 = 4.0;

/// Si un movimiento de (`dx`, `dy`) con el botón pulsado ya es un arrastre.
pub fn is_drag(dx: f32, dy: f32) -> bool {
    dx.hypot(dy) >= DRAG_START
}

/// Dónde se suelta una fila arrastrada (D74).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropTarget {
    /// Una celda del calendario.
    Day(usize),
    /// "No date".
    NoDate,
}
/// Columna izquierda (calendario) y derecha (listas).
const LEFT_X: f32 = 24.0;
const MAX_GRID_W: f32 = 330.0;
const MIN_GRID_W: f32 = 240.0;
/// Lo que el resto del panel ocupa a lo ancho además del calendario.
const BESIDE_GRID: f32 = 430.0;
const GRID_Y: f32 = 68.0;
const MAX_CELL_H: f32 = 44.0;
const GAP: f32 = 24.0;
const RIGHT_MARGIN: f32 = 24.0;
/// Lo que queda por debajo de la última fila útil (el radio de 32 de las esquinas).
const BOTTOM: f32 = 30.0;
const FIELD_H: f32 = 26.0;
/// Etiquetas del editor a la izquierda; sus valores empiezan aquí.
const LABEL_W: f32 = 56.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlannerLayout {
    pub w: f32,
    pub h: f32,
    pub title: Rect,
    pub prev: Rect,
    pub next: Rect,
    pub today: Rect,
    pub close: Rect,
    /// El selector de vista: "Month" y "Next 7 days" (D73).
    pub view_month: Rect,
    pub view_week: Rect,
    pub weekdays: Rect,
    pub grid: Rect,
    pub cell_w: f32,
    pub cell_h: f32,
    pub divider_x: f32,
    pub day_title: Rect,
    pub day_rows: Rect,
    pub day_add: Rect,
    pub nodate_title: Rect,
    pub nodate_rows: Rect,
    pub nodate_add: Rect,
    /// La columna derecha entera en "Next 7 days".
    pub agenda: Rect,
    /// El editor de una tarea, que sustituye a la columna derecha.
    pub editor: EditorLayout,
}

/// El editor de una tarea (spec 6.2): "‹ Back", título, día, hora, lista,
/// repetición, nota, Delete y Done, en la columna derecha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorLayout {
    pub back: Rect,
    pub title: Rect,
    pub day_label: Rect,
    pub day_value: Rect,
    pub no_date: Rect,
    pub hint: Rect,
    pub time_label: Rect,
    pub minus: Rect,
    pub time_value: Rect,
    pub plus: Rect,
    pub clear: Rect,
    pub list_label: Rect,
    pub list_value: Rect,
    pub repeat_label: Rect,
    pub repeat_value: Rect,
    pub note_label: Rect,
    pub note: Rect,
    pub delete: Rect,
    pub done: Rect,
}

impl EditorLayout {
    pub fn all(&self) -> [Rect; 19] {
        [
            self.back,
            self.title,
            self.day_label,
            self.day_value,
            self.no_date,
            self.hint,
            self.time_label,
            self.minus,
            self.time_value,
            self.plus,
            self.clear,
            self.list_label,
            self.list_value,
            self.repeat_label,
            self.repeat_value,
            self.note_label,
            self.note,
            self.delete,
            self.done,
        ]
    }
}

/// El editor de lista (D72): nombre, cinco colores, Delete y Done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListEditorLayout {
    pub panel: Rect,
    pub name: Rect,
    pub swatches: [Rect; 5],
    pub delete: Rect,
    pub done: Rect,
}

/// El editor para un cuerpo de `w`×`h` con la columna derecha desde `x`:
/// las filas cuelgan de arriba, los botones del borde de abajo, y lo que va
/// a la derecha se pega al borde.
fn editor(x: f32, w: f32, h: f32) -> EditorLayout {
    let right = w - RIGHT_MARGIN;
    let right_w = (right - x).max(0.0);
    let field_x = x + LABEL_W;
    let r = |x: f32, y: f32, w: f32, h: f32| Rect::new(x, y, w, h);
    let no_date = r(right - 96.0, 125.0, 96.0, 22.0);
    let value_w = 170.0f32.min(right - field_x);
    EditorLayout {
        back: r(x, 46.0, 76.0, 24.0),
        title: r(x, 80.0, right_w, 30.0),
        day_label: r(x, 124.0, 52.0, 24.0),
        day_value: r(field_x, 124.0, 170.0f32.min(no_date.x - 4.0 - field_x).max(0.0), 24.0),
        no_date,
        hint: r(x, 150.0, right_w, 14.0),
        time_label: r(x, 172.0, 52.0, 24.0),
        minus: r(field_x, 172.0, 24.0, 24.0),
        time_value: r(field_x + 28.0, 172.0, 56.0, 24.0),
        plus: r(field_x + 88.0, 172.0, 24.0, 24.0),
        clear: r(field_x + 116.0, 172.0, 24.0, 24.0),
        list_label: r(x, 206.0, 52.0, 24.0),
        list_value: r(field_x, 206.0, value_w, 24.0),
        repeat_label: r(x, 240.0, 52.0, 24.0),
        repeat_value: r(field_x, 240.0, value_w, 24.0),
        note_label: r(x, 274.0, 52.0, 28.0),
        note: r(field_x, 274.0, (right - field_x).max(0.0), 28.0),
        delete: r(x, h - 56.0, 92.0, 28.0),
        done: r(right - 92.0, h - 56.0, 92.0, 28.0),
    }
}

/// Un menú desplegable de `items` opciones bajo `anchor` (de su ancho), o
/// encima si no cabe hasta `h − 16`.
pub fn menu_rect(anchor: Rect, items: usize, h: f32) -> Rect {
    let mh = items as f32 * MENU_ITEM_H;
    let below = anchor.bottom() + 4.0;
    let y = if below + mh <= h - 16.0 {
        below
    } else {
        (anchor.y - 4.0 - mh).max(4.0)
    };
    Rect::new(anchor.x, y, anchor.w, mh)
}

/// La opción `i` de un menú.
pub fn menu_item(menu: Rect, i: usize) -> Rect {
    Rect::new(menu.x, menu.y + i as f32 * MENU_ITEM_H, menu.w, MENU_ITEM_H)
}

/// El editor de lista bajo `anchor` (el selector de lista del editor) y
/// hasta `right`, o encima si no cabe hasta `h − 16`.
pub fn list_editor(anchor: Rect, right: f32, h: f32) -> ListEditorLayout {
    let ph = 104.0;
    let below = anchor.bottom() + 4.0;
    let y = if below + ph <= h - 16.0 {
        below
    } else {
        (anchor.y - 4.0 - ph).max(4.0)
    };
    let panel = Rect::new(anchor.x, y, (right - anchor.x).max(0.0), ph);
    ListEditorLayout {
        panel,
        name: Rect::new(panel.x + 8.0, panel.y + 8.0, (panel.w - 16.0).max(0.0), 26.0),
        swatches: std::array::from_fn(|i| Rect::new(panel.x + 8.0 + 28.0 * i as f32, panel.y + 42.0, 20.0, 20.0)),
        delete: Rect::new(panel.x + 8.0, panel.bottom() - 30.0, 70.0, 22.0),
        done: Rect::new(panel.right() - 68.0, panel.bottom() - 30.0, 60.0, 22.0),
    }
}

/// La disposición para un cuerpo de `w`×`h`. La barra superior y el
/// calendario cuelgan de arriba; "No date" y su campo, del borde de abajo;
/// la lista del día ocupa lo que queda entre medias.
pub fn layout(w: f32, h: f32) -> PlannerLayout {
    let grid_w = (w - BESIDE_GRID).clamp(MIN_GRID_W, MAX_GRID_W);
    let divider_x = LEFT_X + grid_w + GAP;
    let right_x = divider_x + GAP;
    let cell_h = MAX_CELL_H.min((h - 100.0) / 6.0).max(0.0);
    let right_w = (w - right_x - RIGHT_MARGIN).max(0.0);
    let col = |y: f32, h: f32| Rect::new(right_x, y, right_w, h);
    let nodate_add = col(h - BOTTOM - FIELD_H, FIELD_H);
    let nodate_rows = col(nodate_add.y - 4.0 - 3.0 * ROW_H, 3.0 * ROW_H);
    let nodate_title = col(nodate_rows.y - 22.0, 18.0);
    let day_add = col(nodate_title.y - 12.0 - FIELD_H, FIELD_H);
    let day_rows = col(76.0, (day_add.y - 4.0 - 76.0).max(0.0));
    PlannerLayout {
        w,
        h,
        title: Rect::new(28.0, 12.0, 160.0, 28.0),
        prev: Rect::new(192.0, 14.0, 24.0, 24.0),
        next: Rect::new(220.0, 14.0, 24.0, 24.0),
        today: Rect::new(252.0, 15.0, 60.0, 22.0),
        close: Rect::new(w - 48.0, 14.0, 24.0, 24.0),
        view_month: Rect::new(w - 224.0, 15.0, 64.0, 22.0),
        view_week: Rect::new(w - 156.0, 15.0, 100.0, 22.0),
        weekdays: Rect::new(LEFT_X, 50.0, grid_w, 14.0),
        grid: Rect::new(LEFT_X, GRID_Y, grid_w, 6.0 * cell_h),
        cell_w: grid_w / 7.0,
        cell_h,
        divider_x,
        day_title: col(48.0, 24.0),
        day_rows,
        day_add,
        nodate_title,
        nodate_rows,
        nodate_add,
        agenda: col(48.0, (h - BOTTOM - 48.0).max(0.0)),
        editor: editor(right_x, w, h),
    }
}

impl PlannerLayout {
    /// La celda `i` (0..42) del calendario: fila `i / 7`, columna `i % 7`.
    pub fn cell_rect(&self, i: usize) -> Rect {
        let (row, col) = ((i / 7) as f32, (i % 7) as f32);
        Rect::new(
            self.grid.x + col * self.cell_w,
            self.grid.y + row * self.cell_h,
            self.cell_w,
            self.cell_h,
        )
    }

    /// La celda bajo `p`, si hay una.
    pub fn cell_at(&self, p: Point) -> Option<usize> {
        if !self.grid.contains(p) || self.cell_w <= 0.0 || self.cell_h <= 0.0 {
            return None;
        }
        let col = ((p.x - self.grid.x) / self.cell_w) as usize;
        let row = ((p.y - self.grid.y) / self.cell_h) as usize;
        (row < 6 && col < 7).then_some(row * 7 + col)
    }

    /// El destino bajo `p` al soltar una fila: una celda del calendario, o
    /// "No date" (su título y sus filas) si se ve.
    pub fn drop_target(&self, p: Point, nodate_visible: bool) -> Option<DropTarget> {
        if let Some(i) = self.cell_at(p) {
            return Some(DropTarget::Day(i));
        }
        (nodate_visible && self.nodate_zone().contains(p)).then_some(DropTarget::NoDate)
    }

    /// "No date" como destino de un arrastre: su título y sus filas.
    pub fn nodate_zone(&self) -> Rect {
        let r = self.nodate_rows;
        Rect::new(r.x, self.nodate_title.y, r.w, r.bottom() - self.nodate_title.y)
    }

    /// Cuántas filas de tarea caben en `r`.
    pub fn rows_fit(&self, r: Rect) -> usize {
        (r.h / ROW_H).floor().max(0.0) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_size_layout() {
        let l = layout(760.0, 460.0);
        assert_eq!(l.grid, Rect::new(24.0, 68.0, 330.0, 264.0));
        assert_eq!(l.cell_h, 44.0);
        assert!((l.cell_w - 330.0 / 7.0).abs() < 1e-4);
        assert_eq!(l.rows_fit(l.day_rows), 7);
        assert_eq!(l.rows_fit(l.nodate_rows), 3);
        assert_eq!(l.nodate_add.y, 404.0);
        assert_eq!(l.day_add.y, 262.0);
        assert_eq!(l.nodate_title.y, 300.0);
        assert_eq!(l.day_rows, Rect::new(402.0, 76.0, 334.0, 182.0));
        assert_eq!(l.close, Rect::new(712.0, 14.0, 24.0, 24.0));
        assert_eq!(l.title, Rect::new(28.0, 12.0, 160.0, 28.0));
        assert_eq!(l.divider_x, 378.0);
    }

    #[test]
    fn short_screens_lose_rows_not_columns() {
        let l = layout(760.0, 400.0);
        assert_eq!(l.cell_h, 44.0);
        assert_eq!(l.rows_fit(l.day_rows), 4);
        let l = layout(760.0, 360.0);
        assert!((l.cell_h - 260.0 / 6.0).abs() < 1e-3, "{}", l.cell_h);
        assert_eq!(l.rows_fit(l.day_rows), 3);
        assert_eq!(l.rows_fit(l.nodate_rows), 3);
        for h in [460.0, 400.0, 360.0] {
            let l = layout(760.0, h);
            assert_eq!(l.grid.w, 330.0);
            assert_eq!(l.day_rows.w, 334.0);
            assert!(l.grid.bottom() <= h - 20.0, "the grid fits at {h}");
        }
    }

    #[test]
    fn editor_fits_in_the_right_column() {
        for (w, h) in [(760.0, 460.0), (760.0, 360.0), (700.0, 460.0), (600.0, 400.0)] {
            let l = layout(w, h);
            let e = l.editor;
            let all = e.all();
            for r in all {
                assert!(r.x >= l.day_rows.x && r.right() <= w - 24.0 + 1e-3, "{r:?} at {w}x{h}");
                assert!(r.w > 0.0 && r.h > 0.0 && r.bottom() <= h - 20.0, "{r:?} at {w}x{h}");
            }
            for (i, a) in all.iter().enumerate() {
                for b in &all[i + 1..] {
                    let apart = a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y;
                    assert!(apart, "{a:?} overlaps {b:?} at {w}x{h}");
                }
            }
            assert_eq!(e.delete.y, h - 56.0);
            assert_eq!(e.done.right(), w - 24.0);
            assert!(e.day_value.w > 40.0, "{:?} at {w}x{h}", e.day_value);
        }
        let e = layout(760.0, 460.0).editor;
        assert_eq!(e.title, Rect::new(402.0, 80.0, 334.0, 30.0));
        assert_eq!(e.plus, Rect::new(546.0, 172.0, 24.0, 24.0));
        assert_eq!(e.list_value, Rect::new(458.0, 206.0, 170.0, 24.0));
        assert_eq!(e.repeat_value, Rect::new(458.0, 240.0, 170.0, 24.0));
        assert_eq!(e.note, Rect::new(458.0, 274.0, 278.0, 28.0));
    }

    #[test]
    fn narrow_planners_shrink_the_calendar_first() {
        let l = layout(760.0, 460.0);
        assert_eq!((l.grid.w, l.day_rows.x, l.day_rows.w, l.divider_x), (330.0, 402.0, 334.0, 378.0));
        let l = layout(700.0, 460.0);
        assert_eq!((l.grid.w, l.day_rows.w), (270.0, 334.0));
        assert_eq!(l.weekdays.w, 270.0);
        assert!((l.cell_w - 270.0 / 7.0).abs() < 1e-4);
        let l = layout(600.0, 400.0);
        assert_eq!((l.grid.w, l.day_rows.x, l.day_rows.w), (240.0, 312.0, 264.0));
    }

    #[test]
    fn menus_open_below_or_above() {
        let anchor = Rect::new(458.0, 240.0, 170.0, 24.0);
        let m = menu_rect(anchor, 5, 460.0);
        assert_eq!(m, Rect::new(458.0, 268.0, 170.0, 120.0));
        assert_eq!(menu_item(m, 1), Rect::new(458.0, 292.0, 170.0, 24.0));
        let m = menu_rect(anchor, 8, 360.0);
        assert!(m.bottom() <= anchor.y, "{m:?}");
        assert_eq!(m.h, 192.0);
    }

    #[test]
    fn list_editor_rects() {
        let anchor = Rect::new(458.0, 206.0, 170.0, 24.0);
        let le = list_editor(anchor, 736.0, 460.0);
        assert_eq!(le.panel, Rect::new(458.0, 234.0, 278.0, 104.0));
        assert_eq!(le.name, Rect::new(466.0, 242.0, 262.0, 26.0));
        assert_eq!(le.swatches[1], Rect::new(494.0, 276.0, 20.0, 20.0));
        assert_eq!(le.delete, Rect::new(466.0, 308.0, 70.0, 22.0));
        assert_eq!(le.done, Rect::new(668.0, 308.0, 60.0, 22.0));
        let up = list_editor(Rect::new(458.0, 300.0, 170.0, 24.0), 736.0, 360.0);
        assert!(up.panel.bottom() <= 300.0, "{:?}", up.panel);
    }

    #[test]
    fn view_selector_sits_left_of_close() {
        for (w, h) in [(760.0, 460.0), (600.0, 400.0)] {
            let l = layout(w, h);
            assert!(l.view_week.right() <= l.close.x - 8.0, "{:?} at {w}", l.view_week);
            assert!(l.view_month.right() <= l.view_week.x, "{:?} at {w}", l.view_month);
            assert!(l.view_month.x > l.today.right(), "{:?} at {w}", l.view_month);
            assert_eq!(l.agenda.x, l.day_rows.x);
            assert_eq!(l.agenda.bottom(), h - 30.0);
        }
        let l = layout(760.0, 460.0);
        assert_eq!(l.view_month, Rect::new(536.0, 15.0, 64.0, 22.0));
        assert_eq!(l.view_week, Rect::new(604.0, 15.0, 100.0, 22.0), "\"Próximos 7 días\" (D111)");
        assert_eq!(l.agenda, Rect::new(402.0, 48.0, 334.0, 382.0));
    }

    #[test]
    fn drop_targets_are_days_and_no_date() {
        let l = layout(760.0, 460.0);
        assert_eq!(l.drop_target(l.cell_rect(17).center(), true), Some(DropTarget::Day(17)));
        assert_eq!(l.drop_target(Point::new(500.0, 335.0), true), Some(DropTarget::NoDate));
        assert_eq!(l.drop_target(Point::new(500.0, 305.0), true), Some(DropTarget::NoDate));
        assert_eq!(l.drop_target(Point::new(500.0, 335.0), false), None);
        assert_eq!(l.drop_target(Point::new(500.0, 100.0), true), None);
        assert_eq!(l.drop_target(Point::new(10.0, 10.0), true), None);
    }

    #[test]
    fn drags_start_after_four_dp() {
        assert!(!is_drag(3.0, 0.0));
        assert!(is_drag(3.0, 3.0));
        assert!(is_drag(0.0, -4.0));
    }

    #[test]
    fn cell_at_maps_points_to_days() {
        let l = layout(760.0, 460.0);
        let p = Point::new(24.0 + 3.5 * l.cell_w, 68.0 + 2.5 * 44.0);
        assert_eq!(l.cell_at(p), Some(17));
        assert_eq!(l.cell_rect(17).center(), p);
        assert_eq!(l.cell_at(Point::new(10.0, 10.0)), None);
        assert_eq!(l.cell_at(Point::new(24.0 + 6.9 * l.cell_w, 68.0 + 5.9 * 44.0)), Some(41));
    }
}
