//! El planificador (spec del planificador, 6.2): el notch crece hasta
//! 760×460 dp (`Mode::Planner`) con el mes, el día elegido, "No date" y el
//! editor de una tarea. Se abre desde la página To-do y conserva el teclado
//! mientras está abierto (D63). La disposición está en `core::planner_layout`.

use crate::commands::{Command, TodoCmd};
use crate::gfx::{TextStyle, Weight};
use crate::icons::Icon;
use crate::pages::todo::{check_cmd, entry_row, RowResp};
use crate::state::AppState;
use crate::ui::{wid, wid_n, CursorKind, PillStyle, Ui, WidgetId};
use notchi_core::datetime::{add_months, month_grid, Date};
use notchi_core::geom::{palette, Color, Point, Rect};
use notchi_core::i18n::Text;
use notchi_core::memo::Memo;
use notchi_core::planner_layout::{is_drag, layout, list_editor, menu_item, menu_rect, DropTarget, PlannerLayout, AGENDA_HEADER_H, ROW_H};
use notchi_core::todo::{
    default_time, fmt_day, fmt_heading, fmt_month, fmt_time, step_time, weekday_name, DayEntry, DayMark, EntrySource, EntryState,
    ListColor, Repeat, Task, MAX_LISTS, MAX_LIST_NAME, MAX_NOTE, MAX_OPEN, MAX_TITLE,
};

// Textos de la interfaz (en español, D111).
const TODAY: Text = Text::new("Hoy", "Today");
const NO_DATE: Text = Text::new("Sin fecha", "No date");
const NOTHING_ON_DAY: Text = Text::new("Nada este día", "Nothing on this day");
const ADD_NO_DATE: Text = Text::new("Añadir sin fecha…", "Add without a date…");
const WEEKDAYS: [Text; 7] = [
    Text::new("L", "M"),
    Text::new("M", "T"),
    Text::new("X", "W"),
    Text::new("J", "T"),
    Text::new("V", "F"),
    Text::new("S", "S"),
    Text::new("D", "S"),
];
const BACK: Text = Text::new("Atrás", "Back");
const DAY: Text = Text::new("Día", "Day");
const TIME: Text = Text::new("Hora", "Time");
const NOTE: Text = Text::new("Nota", "Note");
const TITLE_PLACEHOLDER: Text = Text::new("Título de la tarea", "Task title");
const NOTE_PLACEHOLDER: Text = Text::new("Añadir una nota…", "Add a note…");
const HINT: Text = Text::new("Pulse un día del calendario para moverla", "Click a day in the calendar to move it");
const DELETE: Text = Text::new("Eliminar", "Delete");
const DONE: Text = Text::new("Hecha", "Done");
// El botón que cierra el editor de una lista (no marca nada como hecho).
const LIST_DONE: Text = Text::new("Listo", "Done");
const REOPEN: Text = Text::new("Reabrir", "Reopen");
const NO_TIME: &str = "—";
const LIST: Text = Text::new("Lista", "List");
const REPEAT: Text = Text::new("Repetir", "Repeat");
const NEW_LIST_ITEM: Text = Text::new("Nueva lista…", "New list…");
const RENAME: Text = Text::new("Renombrar", "Rename");
const MONTH: Text = Text::new("Mes", "Month");
const NEXT_7_DAYS: Text = Text::new("Próximos 7 días", "Next 7 days");
const NOTHING_THIS_WEEK: Text = Text::new("Nada en los próximos 7 días", "Nothing in the next 7 days");
/// Opacidad del punto de una ocurrencia futura.
const GHOST_ALPHA: f32 = 0.45;
/// Arrastrar: relleno del día de destino y ancho de la fila fantasma.
const DROP_ALPHA: f32 = 0.25;
const GHOST_W: f32 = 220.0;
/// El nombre de una lista nueva.
const NEW_LIST: Text = Text::new("Nueva lista", "New list");

/// Selectores, menús y editor de lista (D72).
const CHIP_SIZE: f32 = 12.5;
const CHIP_RADIUS: f32 = 8.0;
const MENU_RADIUS: f32 = 10.0;
/// Fondo opaco de los menús, un poco más claro que el notch.
const MENU_BG: Color = Color::rgba(0.11, 0.11, 0.12, 1.0);

/// Tamaños de letra y del punto de cada día.
const TITLE_SIZE: f32 = 15.0;
const WEEKDAY_SIZE: f32 = 9.5;
const DAY_SIZE: f32 = 12.0;
const ROW_SIZE: f32 = 13.0;
const SECTION_SIZE: f32 = 12.0;
const LABEL_SIZE: f32 = 11.5;
const VALUE_SIZE: f32 = 13.0;
const HINT_SIZE: f32 = 9.5;
const ARROW_ICON: f32 = 14.0;
const DOT: f32 = 5.0;
/// El punto va a esta distancia del borde inferior de la celda.
const DOT_FROM_BOTTOM: f32 = 9.0;
const CELL_RADIUS: f32 = 8.0;

/// Lo que el planificador recuerda mientras está abierto.
#[derive(Debug, Default)]
pub struct PlannerUi {
    /// El mes que muestra el calendario.
    pub year: i32,
    pub month: u8,
    /// El día elegido.
    pub selected: Date,
    /// Lo que se escribe en "Add to …" y en "Add without a date…".
    pub day_buf: String,
    pub nodate_buf: String,
    /// Primera fila visible de cada lista.
    pub day_scroll: usize,
    pub nodate_scroll: usize,
    /// La tarea abierta en el editor, y la que cargó sus campos.
    pub editing: Option<u64>,
    pub loaded: Option<u64>,
    /// Lo que dicen los campos del editor.
    pub title_buf: String,
    pub note_buf: String,
    /// La vista de la columna derecha, y lo desplazada que está la agenda.
    pub view: PlannerView,
    pub agenda_scroll: usize,
    /// La fila que se está arrastrando (D74).
    pub drag: Option<Drag>,
    /// El menú desplegable abierto en el editor, si hay.
    pub menu: Option<Menu>,
    /// La lista que se está editando (nombre y color), y su nombre.
    pub list_edit: Option<u32>,
    pub list_name_buf: String,
    /// Las marcas del calendario por (revisión del almacén, primer día,
    /// días, hoy): recorren todas las tareas y su historial (O25).
    pub marks: Memo<(u64, Date, usize, Date), Vec<DayMark>>,
}

/// Lo que muestra la columna derecha sin el editor: el día elegido (con "No
/// date") o "Next 7 days" (D73).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlannerView {
    #[default]
    Month,
    Week,
}

/// Una fila arrastrada: su tarea, su título y el color de su lista (D74).
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub id: u64,
    pub title: String,
    pub color: ListColor,
}

/// Los menús desplegables del editor (D72).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    List,
    Repeat,
}

impl PlannerUi {
    /// Al abrir: el día de la tarea si lo tiene, si no hoy, y su mes; con
    /// una tarea, su editor.
    pub fn open_at(today: Date, task: Option<&Task>) -> PlannerUi {
        let mut p = PlannerUi::default();
        p.select(task.and_then(|t| t.date).unwrap_or(today));
        p.editing = task.map(|t| t.id);
        p
    }

    /// Elige `day` y muestra su mes.
    fn select(&mut self, day: Date) {
        self.selected = day;
        self.year = day.year;
        self.month = day.month;
    }

    fn close_editor(&mut self) {
        self.editing = None;
        self.loaded = None;
        self.menu = None;
        self.list_edit = None;
    }
}

/// Dibuja el planificador sobre `body` y atiende su entrada.
pub fn draw(ui: &mut Ui, st: &mut AppState, body: Rect) {
    let l = layout(body.w, body.h);
    let today = Date::of(&st.local);
    let mut cmds = Vec::new();

    top_bar(ui, st, &l, body, today, &mut cmds);
    calendar(ui, st, &l, body, today, &mut cmds);
    let top = Point::new(body.x + l.divider_x, body.y + 50.0);
    ui.c.line(top, Point::new(top.x, body.bottom() - 30.0), Color::white(0.10), 1.0);

    // A la derecha, el editor si hay una tarea abierta (y existe); si no, las listas.
    match st.ui.planner.editing.filter(|id| st.store.todo.task(*id).is_some()) {
        Some(id) => {
            editor(ui, st, &l, body, today, id, &mut cmds);
            overlays(ui, st, &l, body, id, &mut cmds);
        }
        None => {
            st.ui.planner.close_editor();
            match st.ui.planner.view {
                PlannerView::Month => lists(ui, st, &l, body, today, &mut cmds),
                PlannerView::Week => week(ui, st, &l, body, today, &mut cmds),
            }
            drag_layer(ui, st, &l, body, &mut cmds);
        }
    }
    st.cmds.extend(cmds);
}

/// El día elegido con su lista y su campo, y "No date" con los suyos.
fn lists(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date, cmds: &mut Vec<Command>) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let p = &mut st.ui.planner;
    let heading = TextStyle::new(TITLE_SIZE).weight(Weight::Semibold);
    ui.c.text(&fmt_heading(p.selected), at(l.day_title), &heading);
    let full = st.store.todo.open_count() >= MAX_OPEN;
    let entries = st.external.day_view(&st.store.todo, p.selected, today);
    let day_rows = at(l.day_rows);
    let day = list(ui, "planner.day", &entries, day_rows, &mut p.day_scroll, (today, p.selected), cmds);
    if entries.is_empty() {
        let empty = TextStyle::new(SECTION_SIZE).color(palette::TEXT_DIM).center();
        ui.c.text(&NOTHING_ON_DAY, at(l.day_rows), &empty);
    }
    let w = weekday_name(p.selected);
    let placeholder = notchi_core::tf!("Añadir el {w}…", "Add on {w}…");
    let field = ui.text_field(wid("planner.day.add"), at(l.day_add), &mut p.day_buf, &placeholder, MAX_TITLE);
    // Con 200 abiertas el campo conserva lo escrito (D72).
    if field.submitted && !full {
        let title = std::mem::take(&mut p.day_buf);
        cmds.push(Command::Todo(TodoCmd::Add {
            title,
            date: Some(p.selected),
        }));
    }

    let section = TextStyle::new(SECTION_SIZE).weight(Weight::Semibold).color(palette::TEXT_DIM);
    ui.c.text(&NO_DATE, at(l.nodate_title), &section);
    let entries = st.store.todo.no_date_view();
    let nodate_rows = at(l.nodate_rows);
    let nodate = list(
        ui,
        "planner.nodate",
        &entries,
        nodate_rows,
        &mut p.nodate_scroll,
        (today, today),
        cmds,
    );
    let field = ui.text_field(
        wid("planner.nodate.add"),
        at(l.nodate_add),
        &mut p.nodate_buf,
        &ADD_NO_DATE,
        MAX_TITLE,
    );
    if field.submitted && !full {
        let title = std::mem::take(&mut p.nodate_buf);
        cmds.push(Command::Todo(TodoCmd::Add { title, date: None }));
    }
    // Mientras se arrastra, soltar sobre un título no abre el editor (D74).
    if p.drag.is_none() {
        if let Some(id) = day.opened.or(nodate.opened) {
            p.editing = Some(id);
        }
        p.drag = day.drag.or(nodate.drag);
    }
}

/// El editor de la tarea `id` (spec 6.2): título, día, hora y nota, que se
/// aplican al momento (el guardado lleva el debounce de 500 ms), y Delete y
/// Done; "‹ Back" vuelve a las listas (D65).
fn editor(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date, id: u64, cmds: &mut Vec<Command>) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let e = &l.editor;
    let p = &mut st.ui.planner;
    let Some(task) = st.store.todo.task(id) else {
        return;
    };
    if p.loaded != Some(id) {
        p.title_buf = task.title.clone();
        p.note_buf = task.note.clone();
        p.loaded = Some(id);
    }
    let edit = |c: TodoCmd| Command::Todo(c);
    let label = TextStyle::new(LABEL_SIZE).color(palette::TEXT_DIM);
    let value = TextStyle::new(VALUE_SIZE);

    if ui
        .pill(
            wid("planner.edit.back"),
            at(e.back),
            &BACK,
            Some(Icon::ChevronLeft),
            PillStyle::Utility,
        )
        .clicked
    {
        p.close_editor();
        return;
    }

    let title = ui.text_field(
        wid("planner.edit.title"),
        at(e.title),
        &mut p.title_buf,
        &TITLE_PLACEHOLDER,
        MAX_TITLE,
    );
    if title.changed {
        cmds.push(edit(TodoCmd::SetTitle(id, p.title_buf.clone())));
    }

    // El día: el que tiene o "No date"; un clic en el calendario lo cambia.
    ui.c.text(&DAY, at(e.day_label), &label);
    let day = task.date.map_or_else(|| NO_DATE.to_string(), |d| fmt_day(d, today));
    ui.c.text(&day, at(e.day_value), &value);
    if task.date.is_some()
        && ui
            .pill(wid("planner.edit.nodate"), at(e.no_date), &NO_DATE, None, PillStyle::Utility)
            .clicked
    {
        cmds.push(edit(TodoCmd::SetDate(id, None)));
    }
    ui.c.text(&HINT, at(e.hint), &TextStyle::new(HINT_SIZE).color(palette::TEXT_DIM));

    // La hora: − y + a cuartos de hora, × la quita.
    ui.c.text(&TIME, at(e.time_label), &label);
    let start = default_time(&st.local, task.date);
    let dim = palette::TEXT_DIM;
    if ui
        .icon_button(wid("planner.edit.minus"), at(e.minus), Icon::Minus, dim, ARROW_ICON)
        .clicked
    {
        cmds.push(edit(TodoCmd::SetTime(id, Some(step_time(task.time, -1, start)))));
    }
    let time = task.time.map_or_else(|| NO_TIME.to_string(), fmt_time);
    ui.c.text(&time, at(e.time_value), &value.center());
    if ui
        .icon_button(wid("planner.edit.plus"), at(e.plus), Icon::Plus, dim, ARROW_ICON)
        .clicked
    {
        cmds.push(edit(TodoCmd::SetTime(id, Some(step_time(task.time, 1, start)))));
    }
    if task.time.is_some()
        && ui
            .icon_button(wid("planner.edit.clear"), at(e.clear), Icon::Close, dim, ARROW_ICON)
            .clicked
    {
        cmds.push(edit(TodoCmd::SetTime(id, None)));
    }

    // La lista y la repetición, con sus menús (D72).
    ui.c.text(&LIST, at(e.list_label), &label);
    let list = st.store.todo.list(task.list);
    if chip(ui, wid("planner.edit.list"), at(e.list_value), Some(list.color.color()), &list.name) {
        p.menu = Some(Menu::List);
        p.list_edit = None;
    }
    ui.c.text(&REPEAT, at(e.repeat_label), &label);
    if chip(ui, wid("planner.edit.repeat"), at(e.repeat_value), None, task.repeat.label()) {
        p.menu = Some(Menu::Repeat);
        p.list_edit = None;
    }

    ui.c.text(&NOTE, at(e.note_label), &label);
    let note = ui.text_field(wid("planner.edit.note"), at(e.note), &mut p.note_buf, &NOTE_PLACEHOLDER, MAX_NOTE);
    if note.changed {
        cmds.push(edit(TodoCmd::SetNote(id, p.note_buf.clone())));
    }

    let delete = PillStyle::UtilityAccent(palette::RED);
    if ui.pill(wid("planner.edit.delete"), at(e.delete), &DELETE, None, delete).clicked {
        cmds.push(edit(TodoCmd::Delete(id)));
        p.close_editor();
        return;
    }
    let color = st.store.todo.list(task.list).color.color();
    let label = if task.done { REOPEN } else { DONE };
    if ui
        .pill(wid("planner.edit.done"), at(e.done), &label, None, PillStyle::Primary(color))
        .clicked
    {
        // Una hecha se reabre; una abierta (o la siguiente de una repetida) se marca.
        let c = if task.done {
            TodoCmd::Uncheck(id, today)
        } else {
            TodoCmd::Check(id)
        };
        cmds.push(edit(c));
        p.close_editor();
    }
}

/// Una opción de un menú: su texto, el color de su punto si lo lleva y si
/// se puede elegir.
type MenuItem<'a> = (&'a str, Option<Color>, bool);

/// Un selector del editor: fondo de campo, un punto de color si lo hay y su
/// texto. Devuelve si se pulsó.
fn chip(ui: &mut Ui, id: WidgetId, r: Rect, dot: Option<Color>, text: &str) -> bool {
    let resp = ui.button(id, r);
    let bg = if resp.hovered { palette::SURFACE_HOVER } else { palette::SURFACE };
    ui.c.fill_rrect(r, CHIP_RADIUS, bg);
    let mut x = r.x + 10.0;
    if let Some(c) = dot {
        ui.c.fill_circle(Point::new(x + 4.0, r.center().y), 4.0, c);
        x += 14.0;
    }
    let tr = Rect::new(x, r.y, (r.right() - x - 8.0).max(0.0), r.h);
    ui.c.text(text, tr, &TextStyle::new(CHIP_SIZE));
    resp.clicked
}

/// Lo que va encima de todo con el editor abierto (D72): el menú de lista o
/// de repetición, o el editor de lista. Se dibuja al final para quedar
/// encima y registra antes un fondo que se traga los clics de debajo.
fn overlays(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, id: u64, cmds: &mut Vec<Command>) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let todo = &st.store.todo;
    let p = &mut st.ui.planner;
    let Some(task) = todo.task(id) else {
        return;
    };
    if let Some(menu) = p.menu {
        // Un clic fuera de las opciones cierra el menú.
        if ui.interact(wid("planner.menu.backdrop"), body, CursorKind::Arrow).clicked {
            p.menu = None;
            return;
        }
        let (anchor, items): (Rect, Vec<MenuItem>) = match menu {
            Menu::List => {
                let mut items: Vec<MenuItem> = todo
                    .lists
                    .iter()
                    .map(|list| (list.name.as_str(), Some(list.color.color()), true))
                    .collect();
                items.push((&NEW_LIST_ITEM, None, todo.lists.len() < MAX_LISTS));
                items.push((&RENAME, None, true));
                items.push((&DELETE, None, todo.can_delete_list(task.list)));
                (l.editor.list_value, items)
            }
            Menu::Repeat => (l.editor.repeat_value, Repeat::ALL.iter().map(|r| (r.label(), None, true)).collect()),
        };
        let m = menu_rect(anchor, items.len(), body.h);
        let panel = at(m);
        ui.c.fill_rrect(panel.inset(-4.0, -4.0), MENU_RADIUS, MENU_BG);
        ui.c.stroke_rrect(panel.inset(-4.0, -4.0), MENU_RADIUS, Color::white(0.12), 1.0);
        let mut picked = None;
        for (i, (text, dot, enabled)) in items.iter().enumerate() {
            let r = at(menu_item(m, i));
            let resp = ui.button(wid_n("planner.menu.item", i as u64), r);
            if resp.hovered && *enabled {
                ui.c.fill_rrect(r, 6.0, Color::white(0.08));
            }
            let mut x = r.x + 10.0;
            if let Some(c) = dot {
                ui.c.fill_circle(Point::new(x + 4.0, r.center().y), 4.0, *c);
                x += 14.0;
            }
            let color = if *enabled { palette::TEXT } else { palette::DISABLED };
            let tr = Rect::new(x, r.y, (r.right() - x - 8.0).max(0.0), r.h);
            ui.c.text(text, tr, &TextStyle::new(CHIP_SIZE).color(color));
            if resp.clicked && *enabled {
                picked = Some(i);
            }
        }
        let Some(i) = picked else {
            return;
        };
        p.menu = None;
        match menu {
            Menu::Repeat => cmds.push(Command::Todo(TodoCmd::SetRepeat(id, Repeat::ALL[i]))),
            Menu::List => {
                let n = todo.lists.len();
                if i < n {
                    cmds.push(Command::Todo(TodoCmd::SetList(id, todo.lists[i].id)));
                } else if i == n {
                    cmds.push(Command::Todo(TodoCmd::AddList {
                        for_task: id,
                        name: NEW_LIST.to_string(),
                    }));
                } else if i == n + 1 {
                    p.list_edit = Some(task.list);
                    p.list_name_buf = todo.list(task.list).name.clone();
                } else {
                    cmds.push(Command::Todo(TodoCmd::DeleteList(task.list)));
                }
            }
        }
        return;
    }

    let Some(lid) = p.list_edit else {
        return;
    };
    let Some(list) = todo.lists.iter().find(|list| list.id == lid) else {
        p.list_edit = None;
        return;
    };
    let le = list_editor(l.editor.list_value, l.w - 24.0, body.h);
    let panel = at(le.panel);
    // El panel se traga los clics para que no lleguen a la nota de debajo.
    ui.interact(wid("planner.listedit.panel"), panel, CursorKind::Arrow);
    ui.c.fill_rrect(panel, MENU_RADIUS, MENU_BG);
    ui.c.stroke_rrect(panel, MENU_RADIUS, Color::white(0.12), 1.0);
    let name = ui.text_field(
        wid("planner.listedit.name"),
        at(le.name),
        &mut p.list_name_buf,
        &NEW_LIST,
        MAX_LIST_NAME,
    );
    if name.changed {
        cmds.push(Command::Todo(TodoCmd::RenameList(lid, p.list_name_buf.clone())));
    }
    let mut close = name.submitted;
    for (i, color) in ListColor::ALL.iter().enumerate() {
        let r = at(le.swatches[i]);
        if ui.button(wid_n("planner.listedit.color", i as u64), r).clicked {
            cmds.push(Command::Todo(TodoCmd::RecolorList(lid, *color)));
        }
        ui.c.fill_circle(r.center(), r.w / 2.0 - 1.0, color.color());
        if *color == list.color {
            ui.c.stroke_circle(r.center(), r.w / 2.0 + 2.0, Color::white(0.9), 1.5);
        }
    }
    if todo.can_delete_list(lid)
        && ui
            .pill(
                wid("planner.listedit.delete"),
                at(le.delete),
                &DELETE,
                None,
                PillStyle::UtilityAccent(palette::RED),
            )
            .clicked
    {
        cmds.push(Command::Todo(TodoCmd::DeleteList(lid)));
        close = true;
    }
    let done = PillStyle::Primary(list.color.color());
    if ui.pill(wid("planner.listedit.done"), at(le.done), &LIST_DONE, None, done).clicked {
        close = true;
    }
    if close {
        p.list_edit = None;
        ui.blur();
    }
}

/// "Next 7 days" (D73): la columna derecha es una agenda de hoy (con sus
/// atrasadas) a dentro de 6 días, con un encabezado por día y sin los días
/// vacíos; la rueda la desplaza de elemento en elemento.
fn week(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date, cmds: &mut Vec<Command>) {
    let r = l.agenda.offset(body.x, body.y);
    let days = st.external.agenda(&st.store.todo, today, 7);
    let p = &mut st.ui.planner;
    if days.is_empty() {
        let empty = TextStyle::new(SECTION_SIZE).color(palette::TEXT_DIM).center();
        ui.c.text(&NOTHING_THIS_WEEK, r, &empty);
        return;
    }
    // Una lista plana: el encabezado de cada día y sus filas.
    let items: Vec<(Date, Option<&DayEntry>)> = days
        .iter()
        .flat_map(|(d, entries)| std::iter::once((*d, None)).chain(entries.iter().map(move |e| (*d, Some(e)))))
        .collect();
    let height = |item: &(Date, Option<&DayEntry>)| if item.1.is_some() { ROW_H } else { AGENDA_HEADER_H };
    // El desplazamiento más grande deja el último elemento a la vista.
    let mut max_scroll = items.len();
    let mut tail = 0.0;
    while max_scroll > 0 && tail + height(&items[max_scroll - 1]) <= r.h {
        max_scroll -= 1;
        tail += height(&items[max_scroll]);
    }
    if max_scroll > 0 {
        let w = ui.wheel_in(r);
        if w > 0.0 {
            p.agenda_scroll = p.agenda_scroll.saturating_sub(1);
        } else if w < 0.0 {
            p.agenda_scroll += 1;
        }
    }
    p.agenda_scroll = p.agenda_scroll.min(max_scroll);
    let heading = TextStyle::new(SECTION_SIZE).weight(Weight::Semibold).color(palette::TEXT_DIM);
    let mut y = r.y;
    for item in items.iter().skip(p.agenda_scroll) {
        let h = height(item);
        if y + h > r.bottom() + 0.5 {
            break;
        }
        let row = Rect::new(r.x, y, r.w, h);
        match item {
            (d, None) => ui.c.text(&fmt_heading(*d), row, &heading),
            (d, Some(e)) => {
                let resp = entry_row(ui, wid_n("planner.week", d.days() as u64), e, row, today, ROW_SIZE);
                if resp.toggled {
                    cmds.extend(check_cmd(e, *d));
                }
                if p.drag.is_none() {
                    if resp.opened {
                        match e.source {
                            EntrySource::Task(id) => p.editing = Some(id),
                            EntrySource::External(id) => cmds.push(Command::OpenExternal(id)),
                        }
                    }
                    p.drag = drag_start(e, &resp);
                }
            }
        }
        y += h;
    }
}

/// Lo que pasó en una lista este frame: el título que se pulsó y la fila que
/// empezó a arrastrarse.
#[derive(Debug, Default)]
struct ListResp {
    opened: Option<u64>,
    drag: Option<Drag>,
}

/// La fila de `e` empieza a arrastrarse si el puntero ya se movió bastante
/// con el botón pulsado sobre su título (D74). Solo las abiertas y las
/// atrasadas: una proyectada movería la tarea real y una hecha no cambia
/// nada que se vea (D77).
fn drag_start(e: &DayEntry, resp: &RowResp) -> Option<Drag> {
    if !matches!(e.state, EntryState::Open | EntryState::Overdue(_)) {
        return None;
    }
    let (dx, dy) = resp.drag?;
    // Lo de otras apps no se mueve desde aquí.
    let EntrySource::Task(id) = e.source else {
        return None;
    };
    is_drag(dx, dy).then(|| Drag {
        id,
        title: e.title.to_string(),
        color: e.color,
    })
}

/// La fila que se arrastra (D74): resalta el destino bajo el puntero, dibuja
/// la fila fantasma y, al soltar el botón, mueve la tarea a ese día o a "No
/// date". Soltar fuera de un destino solo termina el arrastre.
fn drag_layer(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, cmds: &mut Vec<Command>) {
    let p = &mut st.ui.planner;
    let Some(drag) = p.drag.as_ref() else {
        return;
    };
    let nodate_visible = p.view == PlannerView::Month && p.editing.is_none();
    let rel = |pt: Point| Point::new(pt.x - body.x, pt.y - body.y);
    if let Some((_, pos)) = ui.input.released {
        if let Some(target) = l.drop_target(rel(pos), nodate_visible) {
            let date = match target {
                DropTarget::Day(i) => Some(month_grid(p.year, p.month)[i]),
                DropTarget::NoDate => None,
            };
            cmds.push(Command::Todo(TodoCmd::SetDate(drag.id, date)));
        }
        p.drag = None;
        return;
    }
    // El botón se soltó sin avisar (la captura se perdió): se cancela.
    let (true, Some(m)) = (ui.input.down, ui.input.mouse) else {
        p.drag = None;
        return;
    };
    let color = drag.color.color();
    match l.drop_target(rel(m), nodate_visible) {
        Some(DropTarget::Day(i)) => {
            let cell = l.cell_rect(i).offset(body.x, body.y).inset(2.0, 2.0);
            ui.c.fill_rrect(cell, CELL_RADIUS, color.with_alpha(DROP_ALPHA));
        }
        Some(DropTarget::NoDate) => {
            let zone = l.nodate_zone().offset(body.x, body.y).inset(-4.0, -2.0);
            ui.c.stroke_rrect(zone, CELL_RADIUS, color, 1.0);
        }
        None => {}
    }
    let ghost = Rect::new(m.x - 20.0, m.y - ROW_H / 2.0, GHOST_W, ROW_H);
    ui.c.fill_rrect(ghost, CELL_RADIUS, MENU_BG.mul_alpha(0.9));
    ui.c.icon(
        Icon::Circle,
        Rect::from_center(Point::new(ghost.x + 12.0, ghost.center().y), 14.0, 14.0),
        color,
    );
    let text = Rect::new(ghost.x + 24.0, ghost.y, ghost.w - 30.0, ghost.h);
    ui.c.text(&drag.title, text, &TextStyle::new(ROW_SIZE));
    ui.request_anim();
}

/// El mes con ‹ ›, "Today" y el botón de cerrar (⤡).
fn top_bar(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date, cmds: &mut Vec<Command>) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let p = &mut st.ui.planner;
    let title = TextStyle::new(TITLE_SIZE).weight(Weight::Semibold);
    ui.c.text(&fmt_month(p.year, p.month), at(l.title), &title);
    let dim = palette::TEXT_DIM;
    let mut step = 0;
    if ui
        .icon_button(wid("planner.prev"), at(l.prev), Icon::ChevronLeft, dim, ARROW_ICON)
        .clicked
    {
        step = -1;
    }
    if ui
        .icon_button(wid("planner.next"), at(l.next), Icon::ChevronRight, dim, ARROW_ICON)
        .clicked
    {
        step = 1;
    }
    if step != 0 {
        (p.year, p.month) = add_months(p.year, p.month, step);
    }
    if ui.pill(wid("planner.today"), at(l.today), &TODAY, None, PillStyle::Neutral).clicked {
        p.select(today);
    }
    // El selector de vista: la activa resaltada (D73).
    for (view, rect, text, key) in [
        (PlannerView::Month, l.view_month, MONTH, "planner.view.month"),
        (PlannerView::Week, l.view_week, NEXT_7_DAYS, "planner.view.week"),
    ] {
        let style = if p.view == view {
            PillStyle::Primary(palette::TEXT)
        } else {
            PillStyle::Utility
        };
        if ui.pill(wid(key), at(rect), &text, None, style).clicked {
            p.view = view;
            p.agenda_scroll = 0;
        }
    }
    if ui
        .icon_button(wid("planner.close"), at(l.close), Icon::Collapse, dim, ARROW_ICON)
        .clicked
    {
        cmds.push(Command::ClosePlanner);
    }
}

/// La cuadrícula del mes: hoy recuadrado, el elegido relleno, los días de
/// otros meses atenuados y un punto en los días con tareas (D59). Con el
/// editor abierto, un clic en un día se lo pone a la tarea.
fn calendar(ui: &mut Ui, st: &mut AppState, l: &PlannerLayout, body: Rect, today: Date, cmds: &mut Vec<Command>) {
    let at = |r: Rect| r.offset(body.x, body.y);
    let weekday = TextStyle::new(WEEKDAY_SIZE).color(palette::TEXT_DIM).center();
    for (c, name) in WEEKDAYS.iter().enumerate() {
        let r = Rect::new(l.grid.x + c as f32 * l.cell_w, l.weekdays.y, l.cell_w, l.weekdays.h);
        ui.c.text(name, at(r), &weekday);
    }
    let p = &mut st.ui.planner;
    let days = month_grid(p.year, p.month);
    let (todo, external) = (&st.store.todo, &st.external);
    let marks = p
        .marks
        .get((st.store_rev, days[0], days.len(), today), || {
            external.marks(todo, days[0], days.len(), today)
        })
        .clone();
    let mut picked = None;
    for (i, (&day, mark)) in days.iter().zip(&marks).enumerate() {
        let r = at(l.cell_rect(i));
        let resp = ui.button(wid_n("planner.cell", i as u64), r);
        let cell = r.inset(2.0, 2.0);
        if day == p.selected {
            ui.c.fill_rrect(cell, CELL_RADIUS, Color::white(0.14));
        } else if resp.hovered {
            ui.c.fill_rrect(cell, CELL_RADIUS, Color::white(0.06));
        }
        if day == today {
            ui.c.stroke_rrect(cell, CELL_RADIUS, Color::white(0.5), 1.0);
        }
        let color = if day.month == p.month { palette::TEXT } else { palette::TEXT_FAINT };
        let number = Rect::new(r.x, r.y, r.w, r.h - DOT_FROM_BOTTOM);
        ui.c.text(&day.day.to_string(), number, &TextStyle::new(DAY_SIZE).color(color).center());
        // El de una tarea abierta; si no, el atenuado de una ocurrencia
        // futura (D69); si no, el apagado de un día con algo hecho.
        let dot = match (mark.dot, mark.ghost) {
            (Some(c), _) => Some(c.color()),
            (None, Some(g)) => Some(g.color().mul_alpha(GHOST_ALPHA)),
            (None, None) if mark.did && day <= today => Some(Color::white(0.35)),
            _ => None,
        };
        if let Some(c) = dot {
            ui.c.fill_circle(Point::new(r.center().x, r.bottom() - DOT_FROM_BOTTOM), DOT / 2.0, c);
        }
        if resp.clicked {
            picked = Some(day);
        }
    }
    if let Some(day) = picked {
        p.select(day);
        p.day_scroll = 0;
        // Elegir un día vuelve a la vista Mes, con su lista (D73).
        p.view = PlannerView::Month;
        if let Some(id) = p.editing {
            cmds.push(Command::Todo(TodoCmd::SetDate(id, Some(day))));
        }
    }
}

/// Las filas de una lista que caben en `r`, con la rueda si no caben todas.
/// `days` es (hoy, el día de la lista), para las fechas y para deshacer lo
/// hecho ese día. Devuelve el título que se pulsó y la fila que empieza a
/// arrastrarse.
fn list(
    ui: &mut Ui,
    key: &str,
    entries: &[DayEntry],
    r: Rect,
    scroll: &mut usize,
    days: (Date, Date),
    cmds: &mut Vec<Command>,
) -> ListResp {
    let (today, day) = days;
    let fit = (r.h / ROW_H).floor().max(0.0) as usize;
    let max_scroll = entries.len().saturating_sub(fit);
    if max_scroll > 0 {
        let w = ui.wheel_in(r);
        if w > 0.0 {
            *scroll = scroll.saturating_sub(1);
        } else if w < 0.0 {
            *scroll += 1;
        }
    }
    *scroll = (*scroll).min(max_scroll);
    let mut out = ListResp::default();
    for (i, e) in entries.iter().skip(*scroll).take(fit).enumerate() {
        let row = Rect::new(r.x, r.y + i as f32 * ROW_H, r.w, ROW_H);
        let resp = entry_row(ui, wid(key), e, row, today, ROW_SIZE);
        if resp.toggled {
            cmds.extend(check_cmd(e, day));
        }
        if resp.opened {
            match e.source {
                EntrySource::Task(id) => out.opened = Some(id),
                EntrySource::External(id) => cmds.push(Command::OpenExternal(id)),
            }
        }
        out.drag = out.drag.or(drag_start(e, &resp));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_open_and_overdue_rows_drag() {
        let resp = RowResp {
            toggled: false,
            opened: false,
            drag: Some((20.0, 0.0)),
        };
        let past = Date {
            year: 2026,
            month: 10,
            day: 27,
        };
        for (state, drags) in [
            (EntryState::Open, true),
            (EntryState::Overdue(past), true),
            (EntryState::Done, false),
            (EntryState::Projected, false),
            (EntryState::Event, false),
        ] {
            let e = DayEntry {
                source: EntrySource::Task(1),
                title: "a",
                time: None,
                color: ListColor::Violet,
                state,
            };
            assert_eq!(drag_start(&e, &resp).is_some(), drags, "{state:?}");
        }
    }
}
