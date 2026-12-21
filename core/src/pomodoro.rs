//! Las fases del Pomodoro (sección 5.6 del diseño): concentración, descanso
//! corto y, cada `long_every` concentraciones (o nunca), descanso largo. El
//! tiempo son segundos de reloj de pared que pasa quien llama: si el PC
//! duerme, el tiempo dormido cuenta (D44). Los nombres, el ritmo y lo que
//! arranca solo vienen de los ajustes, con preajustes ([`Preset`], D126).

use crate::settings::PomodoroSettings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RunState {
    Idle,
    Running { ends_at: f64 },
    Paused { remaining: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhaseEnded {
    pub ended: Phase,
    pub next: Phase,
    /// Si la fase siguiente arrancó sola.
    pub auto_started: bool,
}

#[derive(Clone, Debug)]
pub struct Pomodoro {
    pub cfg: PomodoroSettings,
    pub phase: Phase,
    pub run: RunState,
    /// Concentraciones completadas en el ciclo actual (hasta el descanso largo).
    pub cycle_done: u32,
}

impl Phase {
    /// El nombre de siempre (el de un ajuste vacío).
    pub fn label(self) -> &'static str {
        match self {
            Phase::Focus => crate::t!("Concentración", "Focus"),
            Phase::ShortBreak => crate::t!("Descanso", "Break"),
            Phase::LongBreak => crate::t!("Descanso largo", "Long break"),
        }
    }

    pub fn is_break(self) -> bool {
        self != Phase::Focus
    }
}

/// El nombre de `phase` con estos ajustes: el puesto por el usuario o el de
/// siempre.
pub fn phase_name(cfg: &PomodoroSettings, phase: Phase) -> &str {
    let custom = match phase {
        Phase::Focus => &cfg.focus_name,
        Phase::ShortBreak => &cfg.short_name,
        Phase::LongBreak => &cfg.long_name,
    };
    match custom.trim() {
        "" => phase.label(),
        name => name,
    }
}

/// Los preajustes de Ajustes > Pomodoro. Rellenan todo menos el sonido y el
/// abrir al terminar; no se guardan: [`Preset::of`] los reconoce en los valores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    /// 25/5/15 con un descanso largo cada 4 (el de siempre).
    Classic,
    /// 50/10, sin descanso largo.
    LongBlocks,
    /// 55 de trabajo y 5 para descansar la vista, en bucle desde que arranca
    /// Notchi (el caso del propietario).
    ScreenBreak,
}

impl Preset {
    pub const ALL: [Preset; 3] = [Preset::Classic, Preset::LongBlocks, Preset::ScreenBreak];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Classic => crate::t!("Clásico", "Classic"),
            Preset::LongBlocks => crate::t!("Bloques largos", "Long blocks"),
            Preset::ScreenBreak => crate::t!("Pausa de pantalla", "Screen break"),
        }
    }

    pub fn apply(self, c: &mut PomodoroSettings) {
        let (focus, short, long, every, auto_focus, start, names) = match self {
            Preset::Classic => (25, 5, 15, 4, false, false, ["", "", ""]),
            Preset::LongBlocks => (50, 10, 15, 0, false, false, ["", "", ""]),
            Preset::ScreenBreak => (
                55,
                5,
                15,
                0,
                true,
                true,
                [crate::t!("Trabajo", "Work"), crate::t!("Descanse la vista", "Rest your eyes"), ""],
            ),
        };
        c.focus_min = focus;
        c.short_min = short;
        c.long_min = long;
        c.long_every = every;
        c.auto_breaks = true;
        c.auto_focus = auto_focus;
        c.start_on_launch = start;
        c.focus_name = names[0].into();
        c.short_name = names[1].into();
        c.long_name = names[2].into();
    }

    /// El preajuste que dan estos ajustes, o `None` ("Personalizado").
    pub fn of(c: &PomodoroSettings) -> Option<Preset> {
        Self::ALL.into_iter().find(|p| {
            let mut x = c.clone();
            p.apply(&mut x);
            x == *c
        })
    }
}

impl Pomodoro {
    pub fn new(cfg: PomodoroSettings) -> Self {
        Self {
            cfg,
            phase: Phase::Focus,
            run: RunState::Idle,
            cycle_done: 0,
        }
    }

    pub fn phase_duration(&self, phase: Phase) -> f64 {
        let min = match phase {
            Phase::Focus => self.cfg.focus_min,
            Phase::ShortBreak => self.cfg.short_min,
            Phase::LongBreak => self.cfg.long_min,
        };
        (min.max(1) as f64) * 60.0
    }

    pub fn remaining(&self, now: f64) -> f64 {
        match self.run {
            RunState::Idle => self.phase_duration(self.phase),
            RunState::Running { ends_at } => (ends_at - now).max(0.0),
            RunState::Paused { remaining } => remaining,
        }
    }

    /// Fracción transcurrida (0..=1) de la fase actual.
    pub fn progress(&self, now: f64) -> f32 {
        let total = self.phase_duration(self.phase);
        (1.0 - self.remaining(now) / total).clamp(0.0, 1.0) as f32
    }

    pub fn is_running(&self) -> bool {
        matches!(self.run, RunState::Running { .. })
    }

    pub fn start(&mut self, now: f64) {
        self.run = match self.run {
            RunState::Idle => RunState::Running {
                ends_at: now + self.phase_duration(self.phase),
            },
            RunState::Paused { remaining } => RunState::Running { ends_at: now + remaining },
            r @ RunState::Running { .. } => r,
        };
    }

    pub fn pause(&mut self, now: f64) {
        if let RunState::Running { ends_at } = self.run {
            self.run = RunState::Paused {
                remaining: (ends_at - now).max(0.0),
            };
        }
    }

    pub fn toggle(&mut self, now: f64) {
        if self.is_running() {
            self.pause(now)
        } else {
            self.start(now)
        }
    }

    /// Para y vuelve al principio de la fase actual.
    pub fn reset(&mut self) {
        self.run = RunState::Idle;
    }

    /// Cambia a `phase` (elegida por el usuario), parada al principio.
    /// Elegir otra cosa que el descanso largo cuando toca cuenta como
    /// saltárselo: el ciclo vuelve a empezar, como al terminar uno.
    pub fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
        self.run = RunState::Idle;
        if phase != Phase::LongBreak && self.cycle_done >= self.cfg.long_every {
            self.cycle_done = 0;
        }
    }

    /// El nombre de una fase con estos ajustes.
    pub fn name(&self, phase: Phase) -> &str {
        phase_name(&self.cfg, phase)
    }

    /// La sesión de concentración en curso dentro del ciclo y cuántas tiene
    /// (1..=`long_every`), o `None` sin descanso largo.
    pub fn cycle_position(&self) -> Option<(u32, u32)> {
        let every = self.cfg.long_every;
        (every > 0).then(|| (self.cycle_done.min(every - 1) + 1, every))
    }

    fn next_phase(ended: Phase, cycle_done_after: u32, every: u32) -> Phase {
        match ended {
            Phase::Focus if every > 0 && cycle_done_after >= every => Phase::LongBreak,
            Phase::Focus => Phase::ShortBreak,
            Phase::ShortBreak | Phase::LongBreak => Phase::Focus,
        }
    }

    fn advance(&mut self, at: f64) -> PhaseEnded {
        let ended = self.phase;
        if ended == Phase::Focus {
            self.cycle_done += 1;
        }
        let next = Self::next_phase(ended, self.cycle_done, self.cfg.long_every);
        if ended == Phase::LongBreak || self.cfg.long_every == 0 {
            self.cycle_done = 0;
        }
        self.phase = next;
        let auto = if next.is_break() {
            self.cfg.auto_breaks
        } else {
            self.cfg.auto_focus
        };
        self.run = if auto {
            RunState::Running {
                ends_at: at + self.phase_duration(next),
            }
        } else {
            RunState::Idle
        };
        PhaseEnded {
            ended,
            next,
            auto_started: auto,
        }
    }

    /// Termina todas las fases vencidas a `now` y devuelve la última (una
    /// sola, aunque el PC haya dormido varias fases: un solo aviso).
    pub fn tick(&mut self, now: f64) -> Option<PhaseEnded> {
        let mut last = None;
        while let RunState::Running { ends_at } = self.run {
            if now < ends_at {
                break;
            }
            last = Some(self.advance(ends_at));
        }
        last
    }

    /// Segundos hasta el próximo momento en que hace falta despertar: el
    /// final de la fase y, si la cuenta atrás se ve, el próximo cambio de
    /// segundo. `None` si no corre.
    pub fn next_wake(&self, now: f64, visible: bool) -> Option<f64> {
        let RunState::Running { ends_at } = self.run else {
            return None;
        };
        let to_end = (ends_at - now).max(0.0);
        if !visible {
            return Some(to_end);
        }
        let frac = to_end - to_end.floor();
        let second = if frac < 1e-3 { 1.0 } else { frac };
        Some(second.min(to_end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pomo() -> Pomodoro {
        Pomodoro::new(PomodoroSettings::default())
    }

    #[test]
    fn start_pause_resume() {
        let mut p = pomo();
        assert_eq!(p.remaining(0.0), 1500.0);
        p.start(0.0);
        assert_eq!(p.remaining(100.0), 1400.0);
        p.pause(100.0);
        assert_eq!(p.remaining(500.0), 1400.0);
        p.start(500.0);
        assert_eq!(p.remaining(600.0), 1300.0);
        assert!((p.progress(600.0) - (200.0 / 1500.0) as f32).abs() < 1e-6);
    }

    #[test]
    fn set_phase_stops_at_start_of_phase() {
        let mut p = pomo();
        p.start(0.0);
        p.set_phase(Phase::ShortBreak);
        assert_eq!(p.phase, Phase::ShortBreak);
        assert_eq!(p.run, RunState::Idle);
        assert_eq!(p.remaining(50.0), 300.0);
        assert!(p.tick(99999.0).is_none());
        p.start(10.0);
        p.pause(20.0);
        p.set_phase(Phase::Focus);
        assert_eq!(p.run, RunState::Idle);
        assert_eq!(p.remaining(30.0), 1500.0);
    }

    #[test]
    fn durations_follow_settings() {
        let p = Pomodoro::new(PomodoroSettings {
            focus_min: 50,
            ..Default::default()
        });
        assert_eq!(p.remaining(0.0), 3000.0);
    }

    #[test]
    fn breaks_start_alone_focus_waits() {
        let mut p = pomo();
        p.start(0.0);
        assert_eq!(
            p.tick(1500.0),
            Some(PhaseEnded {
                ended: Phase::Focus,
                next: Phase::ShortBreak,
                auto_started: true
            })
        );
        assert!(p.is_running());
        let e = p.tick(1800.0).unwrap();
        assert_eq!((e.next, e.auto_started), (Phase::Focus, false));
        assert_eq!(p.run, RunState::Idle);
    }

    #[test]
    fn long_break_after_four_focus() {
        let mut p = pomo();
        let mut t = 0.0;
        for i in 0..4 {
            p.start(t);
            let e = p.tick(t + 1500.0).unwrap();
            if i < 3 {
                assert_eq!(e.next, Phase::ShortBreak, "concentración {i}");
                assert_eq!(p.tick(t + 1800.0).unwrap().next, Phase::Focus);
                t += 1800.0;
            } else {
                assert_eq!(e.next, Phase::LongBreak);
                let e = p.tick(t + 1500.0 + 900.0).unwrap();
                assert_eq!(e.ended, Phase::LongBreak);
                assert_eq!(p.cycle_done, 0);
            }
        }
    }

    #[test]
    fn a_long_gap_ends_every_elapsed_phase_in_one_tick() {
        let mut p = pomo();
        p.start(0.0);
        assert_eq!(
            p.tick(7200.0),
            Some(PhaseEnded {
                ended: Phase::ShortBreak,
                next: Phase::Focus,
                auto_started: false
            })
        );
        assert_eq!(p.phase, Phase::Focus);
        assert_eq!(p.run, RunState::Idle);
        assert_eq!(p.cycle_done, 1);
        assert_eq!(p.tick(7201.0), None);
    }

    #[test]
    fn next_wake_only_while_running() {
        let mut p = pomo();
        assert_eq!(p.next_wake(0.0, true), None);
        p.start(0.0);
        assert_eq!(p.next_wake(100.0, false), Some(1400.0));
        let w = p.next_wake(100.3, true).unwrap();
        assert!(w > 0.0 && w <= 1.0, "{w}");
        p.pause(200.0);
        assert_eq!(p.next_wake(300.0, true), None);
    }

    #[test]
    fn cycle_position_counts_focus_sessions() {
        let mut p = pomo();
        assert_eq!(p.cycle_position(), Some((1, 4)));
        p.start(0.0);
        p.tick(1500.0);
        p.tick(1800.0);
        assert_eq!(p.phase, Phase::Focus);
        assert_eq!(p.cycle_position(), Some((2, 4)));
    }

    #[test]
    fn auto_breaks_off_waits() {
        let mut p = Pomodoro::new(PomodoroSettings {
            auto_breaks: false,
            ..PomodoroSettings::default()
        });
        p.start(0.0);
        let e = p.tick(1500.0).unwrap();
        assert_eq!((e.next, e.auto_started), (Phase::ShortBreak, false));
        assert_eq!(p.run, RunState::Idle);
    }

    #[test]
    fn phase_labels_in_spanish() {
        assert_eq!(Phase::Focus.label(), "Concentración");
        assert_eq!(Phase::ShortBreak.label(), "Descanso");
        assert_eq!(Phase::LongBreak.label(), "Descanso largo");
    }

    #[test]
    fn a_phase_takes_its_custom_name_or_the_usual_one() {
        let mut c = PomodoroSettings::default();
        assert_eq!(phase_name(&c, Phase::Focus), "Concentración");
        c.focus_name = "Trabajo".into();
        c.short_name = "  ".into();
        assert_eq!(phase_name(&c, Phase::Focus), "Trabajo");
        assert_eq!(phase_name(&c, Phase::ShortBreak), "Descanso", "en blanco es el de siempre");
    }

    #[test]
    fn without_long_breaks_it_loops_focus_and_short_break() {
        let mut p = Pomodoro::new(PomodoroSettings {
            long_every: 0,
            ..Default::default()
        });
        assert_eq!(p.cycle_position(), None);
        let mut t = 0.0;
        for _ in 0..6 {
            p.start(t);
            t += p.phase_duration(p.phase);
            assert_eq!(p.tick(t).unwrap().next, Phase::ShortBreak);
            t += p.phase_duration(p.phase);
            assert_eq!(p.tick(t).unwrap().next, Phase::Focus);
        }
    }

    #[test]
    fn a_long_break_every_two() {
        let mut p = Pomodoro::new(PomodoroSettings {
            long_every: 2,
            ..Default::default()
        });
        let mut t = 0.0;
        let mut seen = Vec::new();
        for _ in 0..4 {
            p.start(t);
            t += p.phase_duration(p.phase);
            let e = p.tick(t).unwrap();
            seen.push(e.next);
            t += p.phase_duration(p.phase);
            p.tick(t);
        }
        assert_eq!(seen, [Phase::ShortBreak, Phase::LongBreak, Phase::ShortBreak, Phase::LongBreak]);
    }

    #[test]
    fn screen_break_runs_by_itself_forever() {
        let mut c = PomodoroSettings::default();
        Preset::ScreenBreak.apply(&mut c);
        assert!(c.start_on_launch && c.auto_focus && c.auto_breaks);
        let mut p = Pomodoro::new(c);
        assert_eq!(p.name(Phase::Focus), "Trabajo");
        assert_eq!(p.name(Phase::ShortBreak), "Descanse la vista");
        p.start(0.0);
        // Diez horas sin tocar nada: sigue en bucle, 55 + 5.
        let e = p.tick(55.0 * 60.0).unwrap();
        assert_eq!((e.next, e.auto_started), (Phase::ShortBreak, true));
        let e = p.tick(60.0 * 60.0).unwrap();
        assert_eq!((e.next, e.auto_started), (Phase::Focus, true));
        p.tick(10.0 * 3600.0);
        assert!(p.is_running());
        assert_eq!(p.phase, Phase::Focus, "a las 10 h justas empieza otra hora de trabajo");
    }

    #[test]
    fn presets_are_recognised_and_any_change_is_custom() {
        let mut c = PomodoroSettings::default();
        assert_eq!(Preset::of(&c), Some(Preset::Classic), "lo de serie es el clásico");
        for p in Preset::ALL {
            p.apply(&mut c);
            assert_eq!(Preset::of(&c), Some(p));
        }
        c.short_min += 1;
        assert_eq!(Preset::of(&c), None);
        // El sonido y el abrir al terminar no cuentan.
        let mut c = PomodoroSettings::default();
        c.sound = false;
        c.open_on_end = false;
        assert_eq!(Preset::of(&c), Some(Preset::Classic));
    }

    #[test]
    fn phases_and_presets_in_english() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::En);
        assert_eq!(Phase::Focus.label(), "Focus");
        assert_eq!(Phase::LongBreak.label(), "Long break");
        assert_eq!(Preset::ScreenBreak.label(), "Screen break");
        let mut c = PomodoroSettings::default();
        Preset::ScreenBreak.apply(&mut c);
        assert_eq!((c.focus_name.as_str(), c.short_name.as_str()), ("Work", "Rest your eyes"));
    }
}
