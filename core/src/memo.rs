//! Un valor calculado que se guarda con la clave de lo que lo decide (O25):
//! el calendario del planificador y el contador de To-do recorren todas las
//! tareas, y en un frame de animación no cambia ninguna.

/// El último valor y su clave. Con la misma clave no se vuelve a calcular.
#[derive(Clone, Debug, PartialEq)]
pub struct Memo<K, V> {
    last: Option<(K, V)>,
}

impl<K, V> Default for Memo<K, V> {
    fn default() -> Self {
        Self { last: None }
    }
}

impl<K: PartialEq, V> Memo<K, V> {
    /// El valor para `key`: el guardado si la clave es la misma, si no `make()`.
    pub fn get(&mut self, key: K, make: impl FnOnce() -> V) -> &V {
        if !self.last.as_ref().is_some_and(|(k, _)| *k == key) {
            self.last = Some((key, make()));
        }
        &self.last.as_ref().expect("se acaba de poner").1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_key_recomputes() {
        let mut m = Memo::default();
        let mut calls = 0;
        assert_eq!(
            *m.get(1, || {
                calls += 1;
                "a"
            }),
            "a"
        );
        assert_eq!(
            *m.get(1, || {
                calls += 1;
                "b"
            }),
            "a"
        );
        assert_eq!(
            *m.get(2, || {
                calls += 1;
                "c"
            }),
            "c"
        );
        assert_eq!(calls, 2);
    }
}
