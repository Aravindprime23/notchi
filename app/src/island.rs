//! Geometría del notch y su animación con muelles.
// Lo que aún no se usa lo usarán los planes siguientes (Música, Shelf, ajustes).
#![allow(dead_code)]

use notchi_core::geom::Rect;
use notchi_core::spring::Spring;

/// Oreja cóncava donde el notch se funde con el borde superior de la
/// pantalla: crece con el radio de las esquinas (cerrado r14 → 10, página
/// r32 → 22, peek r19 → 13, sección 5.5 del diseño).
pub fn shoulder_for(radius: f32) -> f32 {
    (radius * 0.7).round().clamp(2.0, MAX_SHOULDER)
}
/// La oreja más grande que se dibuja (la de una página).
pub const MAX_SHOULDER: f32 = 22.0;
/// Espacio alrededor del notch en el lienzo. Abierto, se rellena con alfa
/// 1/255 para que siga cogiendo el ratón (un margen tolerante para el panel
/// grande); cerrado, queda transparente del todo y los clics pasan.
/// MAX_SHOULDER + HIT_MARGIN se mantiene par (34) para que el borde del
/// cuerpo caiga en un píxel entero al 150 % de escala.
pub const HIT_MARGIN: f32 = 12.0;

/// Afinado de los muelles (rigidez, amortiguación). Al crecer, primero
/// ensancha y luego baja: la altura va un poco por detrás del ancho. Al
/// encoger es casi críticamente amortiguado, para que la píldora pequeña no
/// se aplaste por debajo de su tamaño. Las esquinas nunca oscilan.
const GROW_W: (f32, f32) = (420.0, 30.0); // zeta 0.73
const GROW_H: (f32, f32) = (300.0, 26.0); // zeta 0.75
const SHRINK_W: (f32, f32) = (330.0, 33.0); // zeta 0.91
const SHRINK_H: (f32, f32) = (420.0, 38.0); // zeta 0.93
const RADIUS: (f32, f32) = (420.0, 41.0); // crítico
/// Opacidad del contenido: críticamente amortiguado, tau de unos 38 ms.
const CONTENT: (f32, f32) = (700.0, 52.9);
/// El "tragar" del Shelf: empujón hacia dentro a los muelles de ancho y
/// alto, en dp/s; rebotan solos (D83).
const GULP_KICK: (f32, f32) = (-240.0, -180.0);
/// Retardo antes de que el contenido nuevo empiece a aparecer (segundos).
const FADE_DELAY_GROW: f64 = 0.03;
const FADE_DELAY_SHRINK: f64 = 0.05;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geom {
    pub w: f32,
    pub h: f32,
    /// Radio de las esquinas inferiores.
    pub r: f32,
}

impl Geom {
    pub const fn new(w: f32, h: f32, r: f32) -> Self {
        Self { w, h, r }
    }
}

pub struct Island {
    w: Spring,
    h: Spring,
    r: Spring,
    content: Spring,
    /// Si está puesto, el contenido aparece cuando `now` pasa este instante.
    fade_in_at: Option<f64>,
    target: Geom,
}

impl Island {
    pub fn new(g: Geom) -> Self {
        Self {
            w: Spring::new(g.w, GROW_W.0, GROW_W.1),
            h: Spring::new(g.h, GROW_H.0, GROW_H.1),
            r: Spring::new(g.r, RADIUS.0, RADIUS.1),
            content: Spring::new(1.0, CONTENT.0, CONTENT.1),
            fade_in_at: None,
            target: g,
        }
    }

    pub fn target(&self) -> Geom {
        self.target
    }

    /// Animar hacia `g`. Con `new_content` el contenido hace un fundido
    /// cruzado: el nuevo parte de transparente y aparece poco después de que
    /// el contorno empiece a moverse (la app funde el viejo mientras tanto).
    /// Los muelles conservan valor y velocidad; solo cambia su afinado según
    /// la dirección del cambio.
    pub fn set_target(&mut self, g: Geom, now: f64, new_content: bool) {
        self.target = g;
        let growing = self.tune();
        self.aim();
        if new_content {
            self.content.snap(0.0);
            self.fade_in_at = Some(now + if growing { FADE_DELAY_GROW } else { FADE_DELAY_SHRINK });
        }
    }

    /// Afina los muelles para ir al objetivo desde donde está ahora el
    /// contorno (conservan valor y velocidad). Devuelve si crece.
    fn tune(&mut self) -> bool {
        let g = self.target;
        let growing = g.w * g.h > self.w.value * self.h.value;
        let (tw, th) = if growing { (GROW_W, GROW_H) } else { (SHRINK_W, SHRINK_H) };
        self.w.retune(tw.0, tw.1);
        self.h.retune(th.0, th.1);
        self.r.retune(RADIUS.0, RADIUS.1);
        growing
    }

    /// Apunta cada muelle al objetivo.
    fn aim(&mut self) {
        let g = self.target;
        self.w.set_target(g.w);
        self.h.set_target(g.h);
        self.r.set_target(g.r);
    }

    /// El contenido nuevo aparece desde `alpha` al instante (el mismo
    /// contenido que vuelve a medio fundido), en vez de desde transparente
    /// tras el retardo habitual.
    pub fn resume_content(&mut self, alpha: f32) {
        self.content.snap(alpha.clamp(0.0, 1.0));
        self.content.set_target(1.0);
        self.fade_in_at = None;
    }

    /// Saltar directamente a `g` sin animar.
    pub fn snap(&mut self, g: Geom) {
        self.target = g;
        self.w.snap(g.w);
        self.h.snap(g.h);
        self.r.snap(g.r);
        self.content.snap(1.0);
        self.fade_in_at = None;
    }

    pub fn step(&mut self, dt: f32, now: f64) {
        self.w.step(dt);
        self.h.step(dt);
        self.r.step(dt);
        if let Some(t) = self.fade_in_at {
            if now >= t {
                self.content.set_target(1.0);
                self.fade_in_at = None;
            }
        }
        self.content.step(dt);
    }

    /// El contorno cede un poco y rebota, al soltar algo en el Shelf (D83).
    pub fn gulp(&mut self) {
        self.w.kick(GULP_KICK.0);
        self.h.kick(GULP_KICK.1);
    }

    pub fn settled(&self) -> bool {
        self.fade_in_at.is_none() && self.w.is_settled() && self.h.is_settled() && self.r.is_settled() && self.content.is_settled_eps(0.002)
    }

    pub fn current(&self) -> Geom {
        Geom {
            w: self.w.value.max(20.0),
            h: self.h.value.max(4.0),
            r: self.r.value.max(0.0),
        }
    }

    pub fn content_alpha(&self) -> f32 {
        self.content.value.clamp(0.0, 1.0)
    }

    /// El cuerpo del notch, colgando del borde superior, centrado en `cx` (dp).
    pub fn body_rect_at(&self, cx: f32) -> Rect {
        let g = self.current();
        Rect::new(cx - g.w / 2.0, 0.0, g.w, g.h)
    }

    /// El notch más sus orejas y el margen de clics, centrado en `cx` (dp).
    pub fn canvas_rect_at(&self, cx: f32) -> Rect {
        let g = self.current();
        let side = self.side_room();
        Rect::new(cx - g.w / 2.0 - side, 0.0, g.w + 2.0 * side, g.h + self.bottom_room())
    }

    /// Espacio que la ventana guarda a cada lado del cuerpo: orejas y margen.
    pub fn side_room(&self) -> f32 {
        MAX_SHOULDER + HIT_MARGIN
    }

    /// Espacio que la ventana guarda bajo el cuerpo.
    pub fn bottom_room(&self) -> f32 {
        HIT_MARGIN
    }

    /// Dónde coge el ratón el notch en reposo: su cuerpo.
    pub fn hover_rect_at(&self, cx: f32) -> Rect {
        self.body_rect_at(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLOSED: Geom = Geom::new(150.0, 30.0, 14.0);
    const PAGE: Geom = Geom::new(420.0, 140.0, 32.0);

    /// Avanza a `hz` hasta asentarse (o `max_s`); llama a `each` tras cada frame.
    fn run(i: &mut Island, hz: f32, max_s: f32, mut each: impl FnMut(&Island)) -> f32 {
        let dt = 1.0 / hz;
        let mut t = 0.0;
        while !i.settled() && t < max_s {
            i.step(dt, t as f64);
            t += dt;
            each(i);
        }
        t
    }

    #[test]
    fn gulp_dips_and_returns() {
        let mut i = Island::new(PAGE);
        i.gulp();
        for k in 0..3 {
            i.step(1.0 / 60.0, k as f64 / 60.0);
        }
        let g = i.current();
        assert!(g.w < PAGE.w && g.h < PAGE.h, "{g:?}");
        let t = run(&mut i, 60.0, 1.5, |_| {});
        assert!(i.settled(), "sin asentarse en {t} s");
        assert_eq!(i.current(), PAGE);
    }

    #[test]
    fn island_morphs_closed_to_page_and_settles() {
        let mut i = Island::new(CLOSED);
        i.set_target(PAGE, 0.0, true);
        for n in 1..=180 {
            i.step(1.0 / 60.0, n as f64 / 60.0);
        }
        assert!(i.settled());
        let g = i.current();
        assert!((g.w - 420.0).abs() < 0.5 && (g.h - 140.0).abs() < 0.5);
        assert_eq!(i.content_alpha(), 1.0);
    }

    #[test]
    fn grow_overshoots_a_little_and_shrink_does_not_squash() {
        for hz in [60.0, 144.0] {
            let mut i = Island::new(CLOSED);
            i.set_target(PAGE, 0.0, false);
            let (mut w_peak, mut h_peak): (f32, f32) = (0.0, 0.0);
            let t = run(&mut i, hz, 2.0, |i| {
                w_peak = w_peak.max(i.current().w);
                h_peak = h_peak.max(i.current().h);
            });
            assert!(t < 1.0, "grow at {hz} Hz settled after {t:.2} s");
            assert!(w_peak > PAGE.w && w_peak < PAGE.w * 1.05, "width peaked at {w_peak}");
            assert!(h_peak > PAGE.h && h_peak < PAGE.h * 1.05, "height peaked at {h_peak}");
            i.set_target(CLOSED, 0.0, false);
            let mut least = f32::MAX;
            let t = run(&mut i, hz, 2.0, |i| least = least.min(i.current().w));
            assert!(t < 1.0, "shrink at {hz} Hz settled after {t:.2} s");
            assert!(least >= CLOSED.w - 2.0, "squashed to {least}");
            assert_eq!(i.current(), CLOSED);
        }
    }

    #[test]
    fn rects_follow_the_body() {
        let mut i = Island::new(CLOSED);
        i.snap(PAGE);
        assert_eq!(i.body_rect_at(300.0), Rect::new(90.0, 0.0, 420.0, 140.0));
        let c = i.canvas_rect_at(300.0);
        assert_eq!((c.x, c.w, c.h), (56.0, 488.0, 152.0));
        assert_eq!(i.hover_rect_at(300.0), i.body_rect_at(300.0));
        assert!(i.settled());
    }

    #[test]
    fn shoulder_follows_the_radius() {
        assert_eq!(shoulder_for(14.0), 10.0);
        assert_eq!(shoulder_for(32.0), 22.0);
        assert_eq!(shoulder_for(19.0), 13.0);
        assert_eq!(shoulder_for(3.0), 2.0);
    }
}
