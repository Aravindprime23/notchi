//! La mascota "Bolitas" del notch en reposo y cuándo se entra en reposo
//! (spec de avisos y HUDs, 5.3 y 6.5; D100).
//!
//! La mascota no tiene estado que avance: sus parpadeos y miradas salen de
//! una semilla, así que `pose(now)` y `next_change(now)` son funciones puras
//! y la app solo despierta en los instantes en que algo cambia.

/// Reposo tras este tiempo sin tocar el ratón ni el teclado.
pub const REST_AFTER_S: f64 = 90.0;
/// La mascota se duerme a este tiempo de reposo.
pub const SLEEP_AFTER_S: f64 = 60.0;
/// Un parpadeo, de abierto a abierto.
pub const BLINK_S: f64 = 0.15;
/// Una mirada a un lado, entera.
pub const GLANCE_S: f64 = 1.2;
/// Lo que tardan las pupilas en ir y volver.
pub const GLANCE_RAMP_S: f64 = 0.12;
/// El saludo al volver.
pub const GREET_S: f64 = 0.9;
/// Lo que tardan los ojos en cerrarse al dormirse.
pub const DOZE_S: f64 = 0.4;

/// Lo que impide entrar en reposo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestBlockers {
    pub mascot_on: bool,
    pub minimal: bool,
    /// Abierto, con un aviso o un HUD, o con un arrastre encima.
    pub busy: bool,
    pub music_playing: bool,
    pub fullscreen: bool,
}

/// Si se puede entrar en reposo (spec 6.5): con la mascota activada, sin
/// minimal (no cabe en 6 dp), libre, sin música sonando y sin pantalla
/// completa.
pub fn can_rest(b: &RestBlockers) -> bool {
    b.mascot_on && !b.minimal && !b.busy && !b.music_playing && !b.fullscreen
}

/// Lo que falta para el reposo tras `idle_s` sin entrada (al menos 0).
pub fn rest_wait(idle_s: f64, after_s: f64) -> f64 {
    (after_s - idle_s).max(0.0)
}

/// Cómo está la mascota en un instante.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// 1 abiertos, 0 cerrados.
    pub open: f32,
    /// Hacia dónde miran las pupilas: -1 izquierda, 1 derecha.
    pub look: f32,
    /// 0 despierta, 1 dormida (ojos en arco).
    pub asleep: f32,
    /// 1 mientras saluda (ojos sonrientes).
    pub smile: f32,
    /// Opacidad de los mofletes.
    pub cheeks: f32,
}

/// La mascota desde que entró en reposo.
#[derive(Clone, Debug)]
pub struct Mascot {
    entered: f64,
    seed: u32,
    sleep_after: f64,
    greet_at: Option<f64>,
}

impl Mascot {
    pub fn new(now: f64, seed: u32, sleep_after: f64) -> Self {
        Self {
            entered: now,
            seed,
            sleep_after,
            greet_at: None,
        }
    }

    /// Cuándo entró en reposo.
    pub fn entered(&self) -> f64 {
        self.entered
    }

    fn sleep_at(&self) -> f64 {
        self.entered + self.sleep_after
    }

    /// Los parpadeos hasta dormirse: cuándo empiezan y, si tras él mira a un
    /// lado, hacia dónde (más o menos uno de cada tres).
    pub(crate) fn blinks(&self) -> impl Iterator<Item = (f64, Option<f32>)> + '_ {
        let mut rng = self.seed | 1;
        let mut t = self.entered;
        let end = self.sleep_at();
        std::iter::from_fn(move || {
            t += 4.0 + (xorshift(&mut rng) % 2001) as f64 / 1000.0;
            let r = xorshift(&mut rng);
            let glance = r.is_multiple_of(3).then_some(if r & 8 == 0 { -1.0 } else { 1.0 });
            (t + BLINK_S <= end).then_some((t, glance))
        })
    }

    /// La pose en `now`.
    pub fn pose(&self, now: f64) -> Pose {
        if self.greet_at.is_some_and(|g| now >= g) {
            return Pose {
                open: 1.0,
                look: 0.0,
                asleep: 0.0,
                smile: 1.0,
                cheeks: 0.9,
            };
        }
        let asleep = smoothstep(((now - self.sleep_at()) / DOZE_S) as f32);
        let mut open = 1.0;
        let mut look = 0.0;
        for (b, glance) in self.blinks() {
            if b > now {
                break;
            }
            let t = (now - b) / BLINK_S;
            if t < 1.0 {
                // Se cierran hasta la mitad y se vuelven a abrir.
                open = ((t - 0.5).abs() * 2.0) as f32;
            }
            if let Some(dir) = glance {
                let g = now - (b + BLINK_S);
                if (0.0..GLANCE_S).contains(&g) {
                    let ramp = (g / GLANCE_RAMP_S).min((GLANCE_S - g) / GLANCE_RAMP_S).min(1.0);
                    look = dir * smoothstep(ramp as f32);
                }
            }
        }
        Pose {
            open: open.min(1.0 - asleep),
            look: look * (1.0 - asleep),
            asleep,
            smile: 0.0,
            cheeks: 0.75 + (0.5 - 0.75) * asleep,
        }
    }

    /// Los instantes en que la pose empieza o deja de cambiar.
    fn changes(&self) -> Vec<f64> {
        if let Some(g) = self.greet_at {
            return vec![g, g + GREET_S];
        }
        let mut v = Vec::new();
        for (b, glance) in self.blinks() {
            v.extend([b, b + BLINK_S]);
            if glance.is_some() {
                let g = b + BLINK_S;
                v.extend([g + GLANCE_RAMP_S, g + GLANCE_S - GLANCE_RAMP_S, g + GLANCE_S]);
            }
        }
        v.extend([self.sleep_at(), self.sleep_at() + DOZE_S]);
        v
    }

    /// El siguiente instante tras `now` en que la pose cambia, o `None` si
    /// ya no cambiará (dormida y quieta).
    pub fn next_change(&self, now: f64) -> Option<f64> {
        self.changes().into_iter().filter(|t| *t > now).reduce(f64::min)
    }

    /// Si en `now` la pose se está moviendo (hay que pedir frames): un
    /// parpadeo, las pupilas yendo o volviendo, los ojos cerrándose.
    pub fn animating(&self, now: f64) -> bool {
        if self.greet_at.is_some() {
            return false;
        }
        let dozing = (self.sleep_at()..self.sleep_at() + DOZE_S).contains(&now);
        dozing
            || self.blinks().take_while(|(b, _)| *b <= now).any(|(b, glance)| {
                let g = b + BLINK_S;
                now < g
                    || glance.is_some()
                        && ((g..g + GLANCE_RAMP_S).contains(&now) || (g + GLANCE_S - GLANCE_RAMP_S..g + GLANCE_S).contains(&now))
            })
    }

    /// Volvió el usuario: saluda.
    pub fn greet(&mut self, now: f64) {
        self.greet_at = Some(now);
    }

    /// El saludo terminó.
    pub fn greeting_done(&self, now: f64) -> bool {
        self.greet_at.is_some_and(|g| now >= g + GREET_S)
    }
}

/// Xorshift32: los intervalos de los parpadeos, sin dependencias.
fn xorshift(s: &mut u32) -> u32 {
    let mut x = *s;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *s = x;
    x
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blinks_every_four_to_six_seconds() {
        for seed in [1, 42, 9_000_001] {
            let m = Mascot::new(100.0, seed, SLEEP_AFTER_S);
            let starts: Vec<f64> = m.blinks().map(|b| b.0).filter(|t| *t < 150.0).collect();
            assert!(starts.len() >= 8, "{seed}: {starts:?}");
            let mut prev = 100.0;
            for t in &starts {
                let gap = t - prev;
                assert!((4.0..=6.0).contains(&gap), "{seed}: {gap}");
                prev = *t;
            }
            let mid = starts[0] + BLINK_S / 2.0;
            assert!(m.pose(mid).open < 0.2);
            assert!(m.pose(starts[0] - 0.5).open > 0.99);
        }
    }

    #[test]
    fn about_one_blink_in_three_is_a_glance() {
        let m = Mascot::new(0.0, 7, 400.0);
        let all: Vec<(f64, Option<f32>)> = m.blinks().filter(|b| b.0 < 300.0).collect();
        let glances = all.iter().filter(|b| b.1.is_some()).count() as f64 / all.len() as f64;
        assert!((0.2..=0.5).contains(&glances), "{glances}");
        let (t, dir) = all.iter().find_map(|(t, d)| d.map(|d| (*t, d))).unwrap();
        let held = m.pose(t + BLINK_S + GLANCE_S / 2.0);
        assert!(held.look.abs() > 0.9 && held.look.signum() == dir.signum());
    }

    #[test]
    fn falls_asleep_after_a_minute() {
        let m = Mascot::new(0.0, 3, SLEEP_AFTER_S);
        let p = m.pose(SLEEP_AFTER_S + DOZE_S);
        assert_eq!((p.asleep, p.open), (1.0, 0.0));
        assert!((p.cheeks - 0.5).abs() < 1e-6);
        assert_eq!(m.next_change(SLEEP_AFTER_S + DOZE_S), None);
        assert!(!m.animating(SLEEP_AFTER_S + 30.0));
        assert!(m.next_change(1.0).is_some_and(|t| t > 1.0));
    }

    #[test]
    fn greeting_smiles_then_ends() {
        let mut m = Mascot::new(0.0, 5, SLEEP_AFTER_S);
        m.greet(70.0);
        let p = m.pose(70.1);
        assert_eq!((p.smile, p.asleep, p.open), (1.0, 0.0, 1.0));
        assert!((p.cheeks - 0.9).abs() < 1e-6);
        assert!(!m.greeting_done(70.0 + GREET_S - 0.01));
        assert!(m.greeting_done(70.0 + GREET_S));
        assert_eq!(m.next_change(70.1), Some(70.0 + GREET_S));
    }

    #[test]
    fn minimal_never_rests() {
        let free = RestBlockers {
            mascot_on: true,
            ..Default::default()
        };
        assert!(can_rest(&free));
        assert!(!can_rest(&RestBlockers { minimal: true, ..free }));
        assert!(!can_rest(&RestBlockers { mascot_on: false, ..free }));
        assert!(!can_rest(&RestBlockers { busy: true, ..free }));
        assert!(!can_rest(&RestBlockers {
            music_playing: true,
            ..free
        }));
        assert!(!can_rest(&RestBlockers { fullscreen: true, ..free }));
    }

    #[test]
    fn rest_wait_counts_down() {
        assert_eq!(rest_wait(30.0, 90.0), 60.0);
        assert_eq!(rest_wait(120.0, 90.0), 0.0);
    }
}
