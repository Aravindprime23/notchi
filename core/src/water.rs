//! El registro de agua (sección 5.6 del diseño): lo que se bebe hoy, por
//! horas, y cuándo toca recordar beber (D46). Los tragos se guardan en
//! `data.json` (`Store::water`) durante `KEEP_DAYS` días (D45).

use crate::datetime::{days_from_civil, LocalDateTime};
use crate::settings::WaterSettings;
use serde::{Deserialize, Serialize};

/// Un trago: cuándo (hora local) y cuánto.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WaterEntry {
    pub at: LocalDateTime,
    pub ml: u32,
}

/// Días de registro que se guardan; lo anterior se poda.
pub const KEEP_DAYS: i64 = 30;

fn same_day(a: &LocalDateTime, b: &LocalDateTime) -> bool {
    (a.year, a.month, a.day) == (b.year, b.month, b.day)
}

fn day_number(t: &LocalDateTime) -> i64 {
    days_from_civil(t.year, t.month, t.day)
}

/// Mililitros bebidos el día de `today`.
pub fn today_ml(entries: &[WaterEntry], today: &LocalDateTime) -> u32 {
    entries.iter().filter(|e| same_day(&e.at, today)).map(|e| e.ml).sum()
}

/// Mililitros bebidos en cada hora del día de `today`.
pub fn by_hour(entries: &[WaterEntry], today: &LocalDateTime) -> [u32; 24] {
    let mut h = [0u32; 24];
    for e in entries.iter().filter(|e| same_day(&e.at, today)) {
        h[(e.at.hour as usize).min(23)] += e.ml;
    }
    h
}

/// Porcentaje del objetivo, de 0 a 100 (lo bebido de más no pasa de 100).
pub fn percent(ml: u32, goal_ml: u32) -> u32 {
    if goal_ml == 0 {
        return 0;
    }
    ((ml as u64 * 100 / goal_ml as u64) as u32).min(100)
}

/// Quita los tragos de hace más de `KEEP_DAYS` días.
pub fn prune(entries: &mut Vec<WaterEntry>, today: &LocalDateTime) {
    let oldest = day_number(today) - KEEP_DAYS;
    entries.retain(|e| day_number(&e.at) >= oldest);
}

/// Si toca recordar beber a la hora `now` (D46): con los recordatorios
/// activados, dentro de la franja y sin el objetivo de hoy cumplido, cuando
/// han pasado `every_min` minutos desde lo más reciente de hoy entre el
/// inicio de la franja, el último trago y el último recordatorio.
pub fn reminder_due(now: &LocalDateTime, entries: &[WaterEntry], last_reminder: Option<LocalDateTime>, cfg: &WaterSettings) -> bool {
    if !reminders_apply(now, entries, cfg) {
        return false;
    }
    let from = cfg.from_hour as u32 * 60;
    let m = now.minute_of_day();
    let anchor = entries
        .iter()
        .map(|e| &e.at)
        .chain(last_reminder.as_ref())
        .filter(|t| same_day(t, now))
        .map(|t| t.minute_of_day())
        .fold(from, u32::max);
    m >= anchor + cfg.every_min.max(1)
}

/// Recordatorios activados, dentro de la franja y sin el objetivo de hoy cumplido.
fn reminders_apply(now: &LocalDateTime, entries: &[WaterEntry], cfg: &WaterSettings) -> bool {
    let m = now.minute_of_day();
    let (from, to) = (cfg.from_hour as u32 * 60, cfg.to_hour as u32 * 60);
    cfg.reminders && m >= from && m < to && today_ml(entries, now) < cfg.goal_ml
}

/// Si un recordatorio que venció con el notch abierto sigue haciendo falta al
/// cerrarlo: lo mismo que para avisar, y sin tragos desde ese recordatorio.
pub fn reminder_still_wanted(
    now: &LocalDateTime,
    entries: &[WaterEntry],
    last_reminder: Option<LocalDateTime>,
    cfg: &WaterSettings,
) -> bool {
    if !reminders_apply(now, entries, cfg) {
        return false;
    }
    let since = last_reminder.filter(|r| same_day(r, now)).map(|r| r.minute_of_day());
    since.is_none_or(|r| !entries.iter().any(|e| same_day(&e.at, now) && e.at.minute_of_day() >= r))
}

/// Qué hacer con un recordatorio de agua según lo que pasa en el notch (D52):
/// se ve al vencer si el notch está cerrado; si está abierto, o si una
/// apertura automática lo tapa, espera al cierre; beber o apagar los
/// recordatorios lo anula. `Some(sonido)` = mostrarlo ahora.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ReminderQueue {
    /// Uno pendiente de mostrar al cerrar, y si debe sonar.
    pending: Option<bool>,
}

impl ReminderQueue {
    /// Venció un recordatorio; `open`: el notch está abierto.
    pub fn due(&mut self, open: bool) -> Option<bool> {
        if open {
            self.pending = Some(true);
            None
        } else {
            Some(true)
        }
    }

    /// El notch se abre solo (fin de una fase) con el recordatorio a la vista:
    /// vuelve a salir al cerrar, ya sin sonar.
    pub fn hidden_by_auto_open(&mut self) {
        self.pending = Some(false);
    }

    /// El notch se cerró: el pendiente sale una vez, si aún hace falta.
    pub fn on_collapse(&mut self, still_wanted: bool) -> Option<bool> {
        self.pending.take().filter(|_| still_wanted)
    }

    /// Un trago o los recordatorios apagados: lo pendiente ya no vale.
    pub fn clear(&mut self) {
        self.pending = None;
    }
}

/// "0.25 L", "1.5 L", "2 L".
pub fn fmt_liters(ml: u32) -> String {
    let s = format!("{:.2}", ml as f64 / 1000.0);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    // Coma decimal en español, punto en inglés (D111, D147).
    if crate::i18n::is_en() {
        format!("{s} L")
    } else {
        format!("{} L", s.replace('.', ","))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u8, hour: u8, minute: u8) -> LocalDateTime {
        LocalDateTime {
            year: 2026,
            month: 10,
            day,
            hour,
            minute,
            second: 0,
        }
    }

    fn drink(day: u8, hour: u8, minute: u8, ml: u32) -> WaterEntry {
        WaterEntry {
            at: at(day, hour, minute),
            ml,
        }
    }

    fn sample() -> Vec<WaterEntry> {
        vec![drink(27, 23, 50, 500), drink(28, 8, 0, 250), drink(28, 13, 10, 250)]
    }

    #[test]
    fn today_counts_only_today() {
        assert_eq!(today_ml(&sample(), &at(28, 15, 0)), 500);
    }

    #[test]
    fn by_hour_buckets() {
        let h = by_hour(&sample(), &at(28, 15, 0));
        assert_eq!(h[8], 250);
        assert_eq!(h[13], 250);
        assert_eq!(h.iter().sum::<u32>(), 500);
    }

    #[test]
    fn percent_caps_at_100() {
        assert_eq!(percent(750, 1500), 50);
        assert_eq!(percent(2000, 1500), 100);
        assert_eq!(percent(0, 0), 0);
    }

    #[test]
    fn prune_keeps_30_days() {
        let today = at(28, 12, 0);
        let mut v = vec![
            WaterEntry {
                at: today.add_days(-31),
                ml: 250,
            },
            WaterEntry {
                at: today.add_days(-29),
                ml: 250,
            },
            WaterEntry { at: today, ml: 250 },
        ];
        prune(&mut v, &today);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].at, today.add_days(-29));
    }

    fn cfg() -> WaterSettings {
        WaterSettings::default()
    }

    #[test]
    fn no_reminder_when_off() {
        let c = WaterSettings { reminders: false, ..cfg() };
        assert!(!reminder_due(&at(28, 12, 0), &[], None, &c));
    }

    #[test]
    fn no_reminder_outside_the_window() {
        assert!(!reminder_due(&at(28, 8, 59), &[], None, &cfg()));
        assert!(!reminder_due(&at(28, 18, 0), &[], None, &cfg()));
    }

    #[test]
    fn first_reminder_an_interval_after_the_window_opens() {
        assert!(!reminder_due(&at(28, 9, 59), &[], None, &cfg()));
        assert!(reminder_due(&at(28, 10, 0), &[], None, &cfg()));
    }

    #[test]
    fn a_drink_moves_the_next_reminder() {
        let v = vec![drink(28, 10, 30, 250)];
        assert!(!reminder_due(&at(28, 11, 29), &v, None, &cfg()));
        assert!(reminder_due(&at(28, 11, 30), &v, None, &cfg()));
    }

    #[test]
    fn a_reminder_moves_the_next_one() {
        let last = Some(at(28, 10, 0));
        assert!(!reminder_due(&at(28, 10, 59), &[], last, &cfg()));
        assert!(reminder_due(&at(28, 11, 0), &[], last, &cfg()));
    }

    #[test]
    fn no_reminder_once_goal_reached() {
        let v: Vec<_> = (0..6).map(|i| drink(28, 9, i, 250)).collect();
        for h in 10..18 {
            assert!(!reminder_due(&at(28, h, 0), &v, None, &cfg()), "{h}:00");
        }
    }

    #[test]
    fn yesterday_drinks_do_not_anchor_reminders() {
        let v = vec![drink(27, 17, 50, 250)];
        assert!(!reminder_due(&at(28, 9, 30), &v, Some(at(27, 17, 0)), &cfg()));
        assert!(reminder_due(&at(28, 10, 0), &v, Some(at(27, 17, 0)), &cfg()));
    }

    #[test]
    fn pending_reminder_still_wanted_only_if_nothing_changed() {
        let last = Some(at(28, 10, 0));
        assert!(reminder_still_wanted(&at(28, 10, 40), &[], last, &cfg()));
        // Bebió después del recordatorio.
        assert!(!reminder_still_wanted(&at(28, 10, 40), &[drink(28, 10, 20, 250)], last, &cfg()));
        // Un trago de antes del recordatorio no cuenta.
        assert!(reminder_still_wanted(&at(28, 10, 40), &[drink(28, 9, 50, 250)], last, &cfg()));
        // Apagó los recordatorios, se salió de la franja o llegó al objetivo.
        let off = WaterSettings { reminders: false, ..cfg() };
        assert!(!reminder_still_wanted(&at(28, 10, 40), &[], last, &off));
        assert!(!reminder_still_wanted(&at(28, 18, 5), &[], Some(at(28, 17, 30)), &cfg()));
        let v: Vec<_> = (0..6).map(|i| drink(28, 9, i, 250)).collect();
        assert!(!reminder_still_wanted(&at(28, 10, 40), &v, last, &cfg()));
    }

    #[test]
    fn due_while_closed_shows_with_sound() {
        let mut q = ReminderQueue::default();
        assert_eq!(q.due(false), Some(true));
        assert_eq!(q.on_collapse(true), None);
    }

    #[test]
    fn due_while_open_shows_once_after_collapse() {
        let mut q = ReminderQueue::default();
        assert_eq!(q.due(true), None);
        assert_eq!(q.on_collapse(true), Some(true));
        assert_eq!(q.on_collapse(true), None);
    }

    #[test]
    fn auto_open_requeues_the_visible_reminder_quietly() {
        let mut q = ReminderQueue::default();
        assert_eq!(q.due(false), Some(true));
        q.hidden_by_auto_open();
        assert_eq!(q.on_collapse(true), Some(false));
    }

    #[test]
    fn drink_or_reminders_off_drop_the_pending_one() {
        let mut q = ReminderQueue::default();
        q.due(true);
        q.clear();
        assert_eq!(q.on_collapse(true), None);
    }

    #[test]
    fn a_pending_one_no_longer_wanted_is_dropped() {
        let mut q = ReminderQueue::default();
        q.due(true);
        assert_eq!(q.on_collapse(false), None);
        assert_eq!(q.on_collapse(true), None);
    }

    #[test]
    fn fmt_liters_trims_zeros() {
        assert_eq!(fmt_liters(250), "0,25 L");
        assert_eq!(fmt_liters(750), "0,75 L");
        assert_eq!(fmt_liters(1500), "1,5 L");
        assert_eq!(fmt_liters(2000), "2 L");
    }

    #[test]
    fn liters_use_a_decimal_point_in_english() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::En);
        assert_eq!(fmt_liters(1500), "1.5 L");
        assert_eq!(fmt_liters(250), "0.25 L");
    }
}
