//! Los guardados de `data.json` y `settings.json`, fuera del hilo de UI (O15).
//!
//! La UI serializa y entrega (ruta, bytes); un hilo corto (`notchi-save`)
//! escribe con `save_bytes_atomic` (temporal, `fsync`, respaldo y renombrado)
//! y termina en cuanto la cola se vacía: en reposo no hay hilo. De cada
//! archivo solo se guarda el último estado pedido. Al salir, `flush` espera
//! a que se escriba todo antes de parar nada.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Lo pendiente: por archivo, el último contenido pedido, en orden de llegada.
#[derive(Default)]
struct Queue {
    jobs: Vec<(PathBuf, Vec<u8>)>,
    /// Si hay un hilo escribiendo (o a punto de mirar la cola).
    busy: bool,
    /// Los archivos cuyo último guardado falló: la UI no debe darlos por escritos.
    failed: HashSet<PathBuf>,
}

impl Queue {
    /// Pone `bytes` para `path`, sustituyendo lo que aún no se escribió.
    fn put(&mut self, path: PathBuf, bytes: Vec<u8>) {
        match self.jobs.iter_mut().find(|(p, _)| *p == path) {
            Some(job) => job.1 = bytes,
            None => self.jobs.push((path, bytes)),
        }
    }

    fn take(&mut self) -> Option<(PathBuf, Vec<u8>)> {
        (!self.jobs.is_empty()).then(|| self.jobs.remove(0))
    }
}

#[derive(Default)]
pub struct Saver {
    shared: Arc<(Mutex<Queue>, Condvar)>,
}

impl Saver {
    /// Guarda `bytes` en `path` en segundo plano.
    pub fn save(&self, path: PathBuf, bytes: Vec<u8>) {
        let (lock, _) = &*self.shared;
        let Ok(mut q) = lock.lock() else { return };
        q.failed.remove(&path);
        q.put(path, bytes);
        if q.busy {
            return;
        }
        q.busy = true;
        drop(q);
        let shared = Arc::clone(&self.shared);
        let spawned = std::thread::Builder::new().name("notchi-save".into()).spawn(move || run(&shared));
        if let Err(e) = spawned {
            // Sin hilo, se escribe aquí: perder el guardado sería peor.
            pwarn!("save thread failed to start ({e}); saving on the UI thread");
            run(&self.shared);
        }
    }

    /// Si el último guardado de `path` falló (para volver a intentarlo).
    pub fn failed(&self, path: &PathBuf) -> bool {
        self.shared.0.lock().is_ok_and(|q| q.failed.contains(path))
    }

    /// Espera a que todo lo pedido esté en disco, como mucho `limit`.
    pub fn flush(&self, limit: Duration) {
        let (lock, cv) = &*self.shared;
        let end = Instant::now() + limit;
        let Ok(mut q) = lock.lock() else { return };
        while q.busy {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                pwarn!("save: still writing after {} ms; leaving", limit.as_millis());
                return;
            }
            match cv.wait_timeout(q, left) {
                Ok((g, _)) => q = g,
                Err(_) => return,
            }
        }
    }
}

/// El hilo: escribe hasta vaciar la cola y se va.
fn run(shared: &(Mutex<Queue>, Condvar)) {
    let (lock, cv) = shared;
    loop {
        let job = match lock.lock() {
            Ok(mut q) => match q.take() {
                Some(j) => j,
                None => {
                    q.busy = false;
                    cv.notify_all();
                    return;
                }
            },
            Err(_) => return,
        };
        let (path, bytes) = job;
        if let Err(e) = notchi_core::store::save_bytes_atomic(&path, &bytes) {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            pwarn!("saving {name} failed: {e}");
            if let Ok(mut q) = lock.lock() {
                q.failed.insert(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_the_last_state_of_each_file_is_kept() {
        let mut q = Queue::default();
        q.put("a".into(), b"1".to_vec());
        q.put("b".into(), b"x".to_vec());
        q.put("a".into(), b"2".to_vec());
        assert_eq!(q.take(), Some(("a".into(), b"2".to_vec())));
        assert_eq!(q.take(), Some(("b".into(), b"x".to_vec())));
        assert_eq!(q.take(), None);
    }

    #[test]
    fn saves_land_on_disk_and_the_thread_goes_away() {
        let dir = std::env::temp_dir().join(format!("notchi-saver-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("data.json");
        let saver = Saver::default();
        for i in 0..20 {
            saver.save(path.clone(), format!("{{\"n\":{i}}}").into_bytes());
        }
        saver.flush(Duration::from_secs(5));
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"n\":19}");
        assert!(!saver.shared.0.lock().unwrap().busy, "sin trabajo no queda hilo");
        assert!(!saver.failed(&path));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_save_is_reported() {
        // Un directorio donde va el archivo: no se puede escribir.
        let dir = std::env::temp_dir().join(format!("notchi-saver-fail-{}", std::process::id()));
        let path = dir.join("data.json");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(path.join("x")).unwrap();
        let saver = Saver::default();
        saver.save(path.clone(), b"{}".to_vec());
        saver.flush(Duration::from_secs(5));
        assert!(saver.failed(&path));
        let _ = fs::remove_dir_all(&dir);
    }
}
