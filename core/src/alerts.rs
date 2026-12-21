//! La cola de avisos del notch cerrado (spec del planificador, 6.4; D75):
//! sale uno a la vez, primero las tareas en el orden en que vencieron y
//! después el recordatorio de agua (`water::ReminderQueue`, D53).

use crate::water::ReminderQueue;
use std::collections::VecDeque;

/// Lo siguiente que el notch tiene que avisar, y si suena.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    Task { id: u64, sound: bool },
    Water { sound: bool },
}

/// Los avisos de tareas que esperan (el notch está abierto u otro aviso se ve).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskAlerts {
    queue: VecDeque<(u64, bool)>,
}

impl TaskAlerts {
    /// Venció el aviso de `id` y no puede salir ya: al final de la cola (una
    /// vez).
    pub fn push(&mut self, id: u64, sound: bool) {
        if !self.queue.iter().any(|(q, _)| *q == id) {
            self.queue.push_back((id, sound));
        }
    }

    /// El aviso de `id` se veía y lo tapó la apertura automática del
    /// Pomodoro: vuelve el primero, ya sin sonar.
    pub fn requeue_front(&mut self, id: u64) {
        self.remove(id);
        self.queue.push_front((id, false));
    }

    pub fn remove(&mut self, id: u64) {
        self.queue.retain(|(q, _)| *q != id);
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

/// El siguiente aviso, ahora que el notch está libre (cerrado y sin aviso a
/// la vista): primero las tareas que sigan abiertas, después el agua si aún
/// hace falta (`water_wanted`, D53).
pub fn next_alert(
    tasks: &mut TaskAlerts,
    water: &mut ReminderQueue,
    still_open: impl Fn(u64) -> bool,
    water_wanted: bool,
) -> Option<Alert> {
    while let Some((id, sound)) = tasks.queue.pop_front() {
        if still_open(id) {
            return Some(Alert::Task { id, sound });
        }
    }
    water.on_collapse(water_wanted).map(|sound| Alert::Water { sound })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_come_before_water() {
        let mut tasks = TaskAlerts::default();
        let mut water = ReminderQueue::default();
        assert_eq!(water.due(true), None);
        tasks.push(1, true);
        tasks.push(2, true);
        let mut next = || next_alert(&mut tasks, &mut water, |_| true, true);
        assert_eq!(next(), Some(Alert::Task { id: 1, sound: true }));
        assert_eq!(next(), Some(Alert::Task { id: 2, sound: true }));
        assert_eq!(next(), Some(Alert::Water { sound: true }));
        assert_eq!(next(), None);
    }

    #[test]
    fn water_that_is_no_longer_wanted_does_not_show() {
        let mut tasks = TaskAlerts::default();
        let mut water = ReminderQueue::default();
        water.due(true);
        assert_eq!(next_alert(&mut tasks, &mut water, |_| true, false), None);
    }

    #[test]
    fn pop_skips_tasks_that_are_no_longer_open() {
        let mut tasks = TaskAlerts::default();
        let mut water = ReminderQueue::default();
        tasks.push(1, true);
        tasks.push(2, true);
        assert_eq!(
            next_alert(&mut tasks, &mut water, |id| id != 1, true),
            Some(Alert::Task { id: 2, sound: true })
        );
        assert!(tasks.is_empty());
    }

    #[test]
    fn a_task_hidden_by_auto_open_returns_without_sound() {
        let mut tasks = TaskAlerts::default();
        let mut water = ReminderQueue::default();
        tasks.push(4, true);
        tasks.push(3, true);
        tasks.requeue_front(3);
        assert_eq!(
            next_alert(&mut tasks, &mut water, |_| true, true),
            Some(Alert::Task { id: 3, sound: false })
        );
        assert_eq!(
            next_alert(&mut tasks, &mut water, |_| true, true),
            Some(Alert::Task { id: 4, sound: true })
        );
    }

    #[test]
    fn push_does_not_duplicate_and_remove_drops() {
        let mut tasks = TaskAlerts::default();
        tasks.push(1, true);
        tasks.push(1, true);
        tasks.push(2, true);
        tasks.remove(2);
        let mut water = ReminderQueue::default();
        assert_eq!(
            next_alert(&mut tasks, &mut water, |_| true, true),
            Some(Alert::Task { id: 1, sound: true })
        );
        assert!(tasks.is_empty());
    }
}
