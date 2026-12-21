//! El aviso sonoro de los temporizadores: un sonido del sistema (D48), que
//! sigue el esquema de sonidos y el volumen de Windows.

use windows::core::w;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};

/// "Recordatorio" de Windows; si el esquema no lo tiene, la notificación genérica.
pub fn chime() {
    unsafe {
        if !PlaySoundW(w!("Notification.Reminder"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT).as_bool() {
            let _ = PlaySoundW(w!("SystemNotification"), None, SND_ALIAS | SND_ASYNC);
        }
    }
}
