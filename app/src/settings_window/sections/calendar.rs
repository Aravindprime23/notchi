//! La sección Calendarios: conectar y desconectar Google Calendar y
//! TickTick. Lo que se pega aquí es secreto: una vez conectado no se vuelve
//! a enseñar.

use super::{field_look, link_button, row, wid, wid_n, Ctl, Panel, Rect, RowKind, Ui, FIELD_W};
use crate::services::calendar::{CalendarCmd, CalendarView};
use notchi_core::external::{google_url, ticktick_token, MAX_CALENDARS, MAX_SECRET};
use notchi_core::t;

/// El botón a la derecha del campo, y el hueco entre los dos.
const BUTTON_W: f32 = 104.0;
const GAP: f32 = 8.0;

#[derive(Default)]
pub struct CalendarPane {
    pub view: CalendarView,
    pub cmd: Option<CalendarCmd>,
    google: Entry,
    ticktick: Entry,
}

/// Lo que se está pegando, y si al conectar no valió.
#[derive(Default)]
struct Entry {
    buf: String,
    bad: bool,
}

/// Una fila con un campo y "Conectar"; devuelve lo pegado si `check` lo da
/// por bueno.
fn connect_row(
    ui: &mut Ui,
    ctl: &mut Ctl,
    r: Rect,
    key: &str,
    title: &str,
    entry: &mut Entry,
    check: fn(&str) -> Option<String>,
) -> Option<String> {
    let problem = entry.bad.then_some(t!("No parece válido", "That doesn't look right"));
    let slot = row(ui, r, None, title, problem, FIELD_W + GAP + BUTTON_W, ctl.c());
    let w = (slot.w - GAP - BUTTON_W).max(60.0);
    let field = Rect::new(slot.x, slot.center().y - 15.0, w, 30.0);
    let look = field_look(ctl);
    let hint = t!("Pegar aquí", "Paste it here");
    if ui.text_field_with(wid(key), field, &mut entry.buf, hint, MAX_SECRET, &look).changed {
        entry.bad = false;
    }
    let button = Rect::new(slot.right() - BUTTON_W, slot.y, BUTTON_W, slot.h);
    if !link_button(ui, ctl, wid_n(key, 1), button, t!("Conectar", "Connect")) {
        return None;
    }
    let good = check(&entry.buf);
    entry.bad = good.is_none();
    if good.is_some() {
        entry.buf.clear();
    }
    good
}

pub fn draw(ui: &mut Ui, ctl: &mut Ctl, p: &mut Panel, pane: &mut CalendarPane) {
    let CalendarPane {
        view,
        cmd,
        google,
        ticktick,
    } = pane;

    p.header(ui, ctl, "Google Calendar");
    let n = view.google.len();
    let room = n < MAX_CALENDARS;
    let rows = p.card(ui, ctl, &vec![RowKind::TwoLine; n + room as usize]);
    for (i, (name, status)) in view.google.iter().enumerate() {
        let name = if name.is_empty() { "Google Calendar" } else { name };
        let slot = row(ui, rows[i], None, name, Some(&status.text()), BUTTON_W, ctl.c());
        if link_button(ui, ctl, wid_n("set.cal.google.off", i as u64), slot, t!("Quitar", "Remove")) {
            *cmd = Some(CalendarCmd::RemoveGoogle(i));
        }
    }
    if room {
        let title = t!("Dirección secreta", "Secret address");
        if let Some(url) = connect_row(ui, ctl, rows[n], "set.cal.google", title, google, google_url) {
            *cmd = Some(CalendarCmd::AddGoogle(url));
        }
    }
    p.note(
        ui,
        ctl,
        t!(
            "En calendar.google.com, en un ordenador: Configuración, elija el calendario, «Integrar el calendario» y copie la «Dirección secreta en formato iCal». Es solo de lectura.",
            "On calendar.google.com, on a computer: Settings, pick the calendar, \"Integrate calendar\", and copy the \"Secret address in iCal format\". It is read-only."
        ),
    );

    p.header(ui, ctl, "TickTick");
    let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
    match &view.ticktick {
        Some(status) => {
            let slot = row(ui, rows[0], None, "TickTick", Some(&status.text()), BUTTON_W, ctl.c());
            if link_button(ui, ctl, wid("set.cal.ticktick.off"), slot, t!("Quitar", "Remove")) {
                *cmd = Some(CalendarCmd::TickTick(None));
            }
        }
        None => {
            let title = t!("Token de la API", "API token");
            if let Some(token) = connect_row(ui, ctl, rows[0], "set.cal.ticktick", title, ticktick, ticktick_token) {
                *cmd = Some(CalendarCmd::TickTick(Some(token)));
            }
        }
    }
    p.note(
        ui,
        ctl,
        t!(
            "En ticktick.com: su foto, Configuración, Cuenta, «API Token». Se ven las tareas con fecha; marcar una la completa en TickTick.",
            "On ticktick.com: your avatar, Settings, Account, \"API Token\". Tasks with a date show up; checking one completes it in TickTick."
        ),
    );

    if n > 0 || view.ticktick.is_some() {
        let rows = p.card(ui, ctl, &[RowKind::TwoLine]);
        let slot = row(
            ui,
            rows[0],
            None,
            t!("Sincronizar", "Sync"),
            Some(t!("Cada 10 minutos", "Every 10 minutes")),
            BUTTON_W,
            ctl.c(),
        );
        if link_button(ui, ctl, wid("set.cal.sync"), slot, t!("Ahora", "Now")) {
            *cmd = Some(CalendarCmd::Sync);
        }
    }
}
