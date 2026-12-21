//! Autómata de hover del notch: pasar el ratón por encima lo abre tras un
//! pequeño retardo (así un puntero que cruza el borde superior sin pararse
//! no lo abre), y salir lo cierra tras otro (así una salida fugaz y vuelta
//! no lo cierra ni parpadea). Puro: la app le da el tiempo y programa un
//! temporizador para `next_deadline`.

/// Lo que tiene que pasar antes de abrir, con el puntero dentro (segundos).
pub const OPEN_DELAY_S: f64 = 0.12;
/// Lo que tiene que pasar fuera antes de cerrar (segundos).
pub const CLOSE_DELAY_S: f64 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverEvent {
    Open,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    /// Cerrado, puntero fuera.
    Idle,
    /// Cerrado, puntero dentro desde `since`: abrir en `since + OPEN_DELAY_S`.
    Arming { since: f64 },
    /// Abierto, puntero dentro.
    Open,
    /// Abierto, puntero fuera desde `since`: cerrar en `since + CLOSE_DELAY_S`.
    Leaving { since: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoverFsm {
    state: State,
    /// Lo que espera el puntero dentro antes de abrir; `None`: solo con
    /// clic (ajuste "Open the notch", D105).
    open_delay: Option<f64>,
}

impl Default for HoverFsm {
    fn default() -> Self {
        Self::new()
    }
}

impl HoverFsm {
    pub fn new() -> Self {
        Self {
            state: State::Idle,
            open_delay: Some(OPEN_DELAY_S),
        }
    }

    /// Cambia el retardo de apertura (`None`: el puntero no abre, un clic sí).
    pub fn set_open_delay(&mut self, delay: Option<f64>) {
        self.open_delay = delay;
        if delay.is_none() && matches!(self.state, State::Arming { .. }) {
            self.state = State::Idle;
        }
    }

    /// El puntero está sobre el notch en `now`.
    pub fn pointer_inside(&mut self, now: f64) {
        self.state = match self.state {
            State::Idle if self.open_delay.is_none() => State::Idle,
            State::Idle => State::Arming { since: now },
            State::Leaving { .. } => State::Open,
            s => s,
        };
    }

    /// El puntero ha salido del notch en `now`.
    pub fn pointer_outside(&mut self, now: f64) {
        self.state = match self.state {
            State::Arming { .. } => State::Idle,
            State::Open => State::Leaving { since: now },
            s => s,
        };
    }

    pub fn is_open(&self) -> bool {
        matches!(self.state, State::Open | State::Leaving { .. })
    }

    /// Cuándo hay que llamar a [`HoverFsm::tick`] para que pase algo.
    pub fn next_deadline(&self) -> Option<f64> {
        match self.state {
            State::Arming { since } => Some(since + self.open_delay.unwrap_or(OPEN_DELAY_S)),
            State::Leaving { since } => Some(since + CLOSE_DELAY_S),
            State::Idle | State::Open => None,
        }
    }

    /// Avanza el reloj a `now`: abre o cierra si venció el plazo.
    pub fn tick(&mut self, now: f64) -> Option<HoverEvent> {
        match self.state {
            State::Arming { since } if now + 1e-9 >= since + self.open_delay.unwrap_or(OPEN_DELAY_S) => {
                self.state = State::Open;
                Some(HoverEvent::Open)
            }
            State::Leaving { since } if now + 1e-9 >= since + CLOSE_DELAY_S => {
                self.state = State::Idle;
                Some(HoverEvent::Close)
            }
            _ => None,
        }
    }

    /// Abrir ya, sin esperar el retardo: un clic sobre el notch cerrado, o
    /// el puntero que vuelve mientras aún se está cerrando. Salir después
    /// lo cierra como siempre.
    pub fn open_now(&mut self) {
        self.state = State::Open;
    }

    /// Cerrar ya, pase lo que pase (pantalla completa, Salir, un menú).
    pub fn force_close(&mut self) {
        self.state = State::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_pass_does_not_open() {
        let mut h = HoverFsm::new();
        h.pointer_inside(0.0);
        h.pointer_outside(0.05);
        assert_eq!(h.tick(0.2), None);
        assert!(!h.is_open());
    }

    #[test]
    fn dwell_opens_after_120ms() {
        let mut h = HoverFsm::new();
        h.pointer_inside(0.0);
        assert_eq!(h.tick(0.10), None);
        assert_eq!(h.next_deadline(), Some(0.12));
        assert_eq!(h.tick(0.12), Some(HoverEvent::Open));
        assert!(h.is_open());
        assert_eq!(h.next_deadline(), None);
    }

    #[test]
    fn brief_exit_and_return_keeps_open() {
        let mut h = HoverFsm::new();
        h.pointer_inside(0.0);
        assert_eq!(h.tick(0.12), Some(HoverEvent::Open));
        h.pointer_outside(1.0);
        h.pointer_inside(1.2);
        assert_eq!(h.tick(1.4), None);
        assert!(h.is_open());
    }

    #[test]
    fn exit_closes_after_350ms() {
        let mut h = HoverFsm::new();
        h.pointer_inside(0.0);
        h.tick(0.12);
        h.pointer_outside(1.0);
        assert_eq!(h.next_deadline(), Some(1.35));
        assert_eq!(h.tick(1.35), Some(HoverEvent::Close));
        assert!(!h.is_open());
    }

    #[test]
    fn force_close_resets_everything() {
        let mut h = HoverFsm::new();
        h.pointer_inside(0.0);
        h.tick(0.12);
        h.force_close();
        assert!(!h.is_open());
        assert_eq!(h.next_deadline(), None);
        assert_eq!(h.tick(5.0), None);
    }

    #[test]
    fn open_now_then_leaving_closes_after_350ms() {
        // Reapertura inmediata (el puntero vuelve mientras aún se cierra) o clic:
        // el autómata queda Open y la salida sigue cerrándolo.
        let mut h = HoverFsm::new();
        h.open_now();
        assert!(h.is_open());
        assert_eq!(h.next_deadline(), None);
        h.pointer_outside(1.0);
        assert_eq!(h.next_deadline(), Some(1.35));
        assert_eq!(h.tick(1.35), Some(HoverEvent::Close));
        assert!(!h.is_open());
    }

    #[test]
    fn hover_click_only_never_arms() {
        let mut h = HoverFsm::new();
        h.set_open_delay(None);
        h.pointer_inside(1.0);
        assert_eq!(h.next_deadline(), None);
        assert_eq!(h.tick(11.0), None);
        h.open_now();
        assert!(h.is_open(), "un clic sigue abriendo");
    }

    #[test]
    fn a_slow_hover_waits_longer() {
        let mut h = HoverFsm::new();
        h.set_open_delay(Some(0.30));
        h.pointer_inside(1.0);
        assert_eq!(h.tick(1.2), None);
        assert_eq!(h.tick(1.3), Some(HoverEvent::Open));
    }
}
